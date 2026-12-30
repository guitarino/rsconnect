# rsconnect_freya: LLM reference

Freya bindings for rsconnect state. Register `FREYA_REMOTE` with `rsconnect::add_remote` before creating state. Registration is per thread. Every tracked read of a signal, computed, or reactive-struct field from a Freya context (component render, effect body, task) then subscribes that context to the node's mirrored remote signal, a Freya `State<()>` standing in for it. Writes re-render components and re-run effects with no manual notify.

## Facts

- Public surface: `FREYA_REMOTE: rsconnect::Remote` plus the reactive-setup hooks `use_reactive_provider` and `use_reactive_state`. Everything else is rsconnect and freya APIs.
- Depends on freya 0.5 with default features off, so only the reactive runtime is compiled in. The app must add `freya` itself with the windowing/GPU features it needs, and cargo unifies both into one freya-core instance. That sharing is required because every hook is thread-local. A freya version outside the 0.5 range resolves a second copy, and the mirrored remote signals never reach the app's contexts.
- Single-threaded like rsconnect: handles are `!Send + !Sync`, the mirrored remote signals live in thread-locals, and registration is per thread.
- Pair with `rsconnect_macros` (`#[reactive]`, `#[reactive_derived]`) for multi-signal state. The remote mirrors any rsconnect node, raw signals included.

## Complete example

```rust
use freya::prelude::*;
use rsconnect_freya::FREYA_REMOTE;
use rsconnect_macros::{reactive, reactive_derived};

#[reactive(counter, counter_derived)]
struct Counter { count: i32 }

#[reactive_derived(counter_derived, counter)]
trait CounterDerived {
    fn doubled(&self) -> i32 { *self.get_count() * 2 }
}

fn main() {
    rsconnect::add_remote(FREYA_REMOTE); // before creating state, per thread

    let counter = counter::Reactive::new(Counter { count: 0 });

    launch(LaunchConfig::new().with_window(WindowConfig::new(move || {
        let count = *counter.get_count();       // tracked: subscribes the render
        let doubled = *counter.get_doubled();   // derived values mirror like signals
        rect()
            .child(label().text(format!("Count: {count}, doubled: {doubled}")))
            .child(Button::new().on_press({
                let counter = counter.clone();
                move |_| {
                    let mut counter = counter.clone();
                    counter.change_count(|c| *c += 1); // the write alone re-renders
                }
            }).child("Increment"))
    })));
}
```

## Semantics

- Mirrored remote signal: one `State<()>` per node, created at node creation while the remote is registered. Freya notifies on every write regardless of value, so the mirrored remote signal carries change only. The value readers need comes from rsconnect itself.
- Subscription: tracked reads forward through `read_signal`, and the current Freya context subscribes to the mirrored remote signal. Dependencies are re-collected per render, so a branch that stops reading a value stops depending on it. Untracked reads (`peek`/`get_untracked`/`with_untracked`) never reach the remote. `rsconnect::untrack` suspends both sides: the body runs under a throwaway `ReactiveContext`, so Freya reads inside subscribe it instead of the caller's context.
- Notification timing: writes to the mirrored remote signals happen synchronously inside rsconnect propagation. Component renders re-render. Global and component effects re-run on the next task poll. Notifications between polls coalesce into one re-run.
- Batching: `run_action` (and the `batch` alias) defers writes to the mirrored remote signals and flushes once at the outermost action with the final state. Nested actions compose. `start_batch`/`end_batch` do not chain through remotes. Use `run_action` instead.
- Leak gate: reads performed while an rsconnect effect is current never subscribe the surrounding Freya context, because the read belongs to the rsconnect effect. Without the gate, internal reads would re-run Freya effects forever. Legitimate Freya reads inside a `run_action` closure still subscribe.
- Lifecycle: disposing a node disposes the scope owning its mirrored remote signal (`remove_signal`). Dropping the last reactive-struct handle disposes its scope and tears down its mirrored remote signals. `remove_remote(FREYA_REMOTE)` clears pending writes and disposes every mirrored remote signal. Re-adding resumes mirroring only for state created afterwards. Thread-exit teardown while mirrored remote signals are still live is safe: the hooks reach thread-locals with `try_with`.
- Hook chaining: the remote composes with other registered remotes. Hooks fire in registry order around each operation, and each remote keeps its own mirrored remote signals.

## Reactive setup

Call `use_reactive_provider(&setup)` to own a `rsconnect::ReactiveSetup`'s state in one component, and read it from descendants with `use_reactive_state`:

```rust
use freya::prelude::*;
use rsconnect::ReactiveSetup;
use rsconnect_freya::{use_reactive_provider, use_reactive_state};
use rsconnect_macros::reactive;

#[reactive(counter)]
struct Counter { count: i32 }

#[derive(PartialEq)]
struct CounterLabel;

impl Component for CounterLabel {
    fn render(&self) -> impl IntoElement {
        let count = use_reactive_state::<counter::Reactive, _>(|c| *c.get_count());
        label().text(format!("Count: {count}"))
    }
}

fn app() -> impl IntoElement {
    let setup = ReactiveSetup::new(|| counter::Reactive::new(Counter { count: 0 }));
    use_reactive_provider(&setup); // you own the state for this subtree
    rect().child(CounterLabel).into_element()
}
```

- Call the provider hook once per component instance: you run the factory once, Freya provides the state through context, and unmounting the component disposes its scope (Freya drops hook values with the component), so the state's graph leaves with the UI. The hook returns the state. Read and write it directly from the owning component.
- `use_reactive_state::<S, _>(read)` fetches S from context (panics when no ancestor provided that type) and runs `read` during render. Any tracked rsconnect read in that render subscribes the component through the remote, not just the reads inside that call: pull out S and read individual signals later in the same render and those subscribe too. Untracked reads don't.
- Bounds: `S: Clone + 'static`, because Freya context stores values by type. `#[reactive]` handles clone as reference-count increments. Context identifies state by type: one provider per state type per component tree, and nesting a second provider of the same type shadows the first for its subtree.

## Gotchas

1. Register before creating state, per thread. State created earlier, or while the remote is removed, has no mirrored remote signal: reads still work but nothing subscribes. Re-adding mirrors only state created after it.
2. Keep the app's `freya` dependency inside the 0.5 range so cargo resolves one runtime copy. Two copies mean thread-local mirrored remote signals that never reach the app's contexts.
3. Mirrored remote signals are Freya global states, which Freya leaks by design (`Box::leak`), one unit-payload state per node. Disposal stops notifications and returns the rsconnect graph to baseline (`rsconnect::count()` verifies). The small per-node allocations are not reclaimed.
4. Writes from event handlers (`on_press` and friends) notify synchronously. No flush call is needed.
5. No executor helper ships with this crate. `rsconnect::resource` and `scoped_future` take a user-provided spawner: drive them from a Freya task or any single-threaded executor you control.
6. Handles never cross threads. Each thread registers the remote and builds its own state. The workspace README's Threads section covers the snapshot-and-rebuild pattern.