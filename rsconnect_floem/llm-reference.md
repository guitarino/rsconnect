# rsconnect_floem: LLM reference

Floem bindings for rsconnect state. Register `FLOEM_REMOTE` with `rsconnect::add_remote` before creating state. Registration is per thread. Every tracked read of a signal, computed, or reactive-struct field from a Floem context (view update, effect body, event handler) then subscribes that context to the node's mirrored remote signal, a Floem `RwSignal<()>` standing in for it. Writes update views and re-run effects with no manual notify.

## Facts

- Public surface: `FLOEM_REMOTE: rsconnect::Remote` plus the reactive-setup hooks `use_reactive_provider` and `use_reactive_state`. Everything else is rsconnect and floem APIs.
- The library depends on `floem_reactive` 0.3 only, so no windowing or GPU stack compiles into it. The app adds `floem` itself (inside the 0.3 range) with the features it needs; cargo unifies both into one reactive runtime. That sharing is required because every hook is thread-local. A floem version outside the 0.3 range resolves a second copy, and the mirrored remote signals never reach the app's contexts. The full `floem` crate appears only behind the crate's `windowed-tests` feature, which the integration suite's windowed tier uses.
- Single-threaded like rsconnect: handles are `!Send + !Sync`, the mirrored remote signals live in thread-locals, and registration is per thread.
- Pair with `rsconnect_macros` (`#[reactive]`, `#[reactive_derived]`) for multi-signal state. The remote mirrors any rsconnect node, raw signals included.

## Complete example

```rust
use floem::prelude::*;
use rsconnect_floem::FLOEM_REMOTE;
use rsconnect_macros::{reactive, reactive_derived};

#[reactive(counter, counter_derived)]
struct Counter { count: i32 }

#[reactive_derived(counter_derived, counter)]
trait CounterDerived {
    fn doubled(&self) -> i32 { *self.get_count() * 2 }
}

fn main() {
    rsconnect::add_remote(FLOEM_REMOTE); // before creating state, per thread

    let counter = counter::Reactive::new(Counter { count: 0 });

    Application::launch(move || {
        Stack::horizontal()
            .children((
                Button::new().children("Increment").on_click({
                    let mut counter = counter.clone();
                    move |_| { counter.change_count(|c| *c += 1); } // the write alone updates the view
                }),
                Label::new(move || {
                    format!("Count: {}, doubled: {}", *counter.get_count(), *counter.get_doubled())
                }),
            ))
            .style(|s| s.size_full().items_center().justify_center().gap(10))
    });
}
```

## Semantics

- Mirrored remote signal: one `RwSignal<()>` per node, created at node creation while the remote is registered, owned by a dedicated `floem_reactive::Scope`. Floem notifies on every write regardless of value, so the mirrored remote signal carries change only. The value readers need comes from rsconnect itself.
- Subscription: tracked reads forward through `read_signal`, and the current Floem context subscribes to the mirrored remote signal. Dependencies are re-collected per update, so a branch that stops reading a value stops depending on it. Untracked reads (`peek`/`get_untracked`/`with_untracked`) never reach the remote. `rsconnect::untrack` suspends both sides: the body runs under Floem's own tracking suspension (`Effect::untrack`), restored on every path including panics.
- Notification timing: writes to the mirrored remote signals happen inside rsconnect propagation. Views update and effects re-run at the end of the current callback or batch, or immediately when no callback is running. Notifications between runs coalesce into one re-run.
- Batching: `run_action` (and the `batch` alias) defers writes to the mirrored remote signals and flushes once at the outermost action with the final state, in a single Floem `Effect::batch`. Nested actions compose. A panicking action still flushes what it committed, then re-raises. `start_batch`/`end_batch` do not chain through remotes. Use `run_action` instead.
- Leak gate: reads performed by rsconnect-internal effects (mirror effects, computed getters, flush cascades) never subscribe the surrounding Floem context, because the read belongs to the rsconnect effect. Floem refines the gate further: a Floem effect re-running synchronously inside a mirror's write phase still subscribes, which a blanket "any rsconnect effect is current" gate would drop. Without the gate, internal reads would re-run Floem effects forever.
- Lifecycle: disposing a node disposes the scope owning its mirrored remote signal (`remove_signal`). Dropping the last reactive-struct handle disposes its scope and tears down its mirrored remote signals. `remove_remote(FLOEM_REMOTE)` clears pending writes and disposes every mirrored remote signal. State that existed at removal stays silent even after re-adding; only state created afterwards mirrors. Thread-exit teardown while mirrored remote signals are still live is safe: the hooks reach thread-locals with `try_with`.
- Hook chaining: the remote composes with other registered remotes. Hooks fire in registry order around each operation, and each remote keeps its own mirrored remote signals.

## Reactive setup

Call `use_reactive_provider(&setup)` in the view that should own a `rsconnect::ReactiveSetup`'s state, and read it from descendant views with `use_reactive_state`:

```rust
use floem::prelude::*;
use rsconnect::ReactiveSetup;
use rsconnect_floem::{FLOEM_REMOTE, use_reactive_provider, use_reactive_state};
use rsconnect_macros::reactive;

#[reactive(counter)]
struct Counter { count: i32 }

fn counter_label() -> impl IntoView {
    let counter = use_reactive_state(|counter: &counter::Reactive| counter.clone());
    Label::new(move || format!("Count: {}", *counter.get_count()))
}

fn main() {
    rsconnect::add_remote(FLOEM_REMOTE);
    let setup = ReactiveSetup::new(|| counter::Reactive::new(Counter { count: 0 }));
    Application::launch(move || {
        let counter = use_reactive_provider(&setup); // provider in the root view position
        Stack::horizontal().children((
            Button::new().children("Increment").on_click({
                let mut counter = counter.clone();
                move |_| { counter.change_count(|count| *count += 1); }
            }),
            counter_label(), // built inside the provided subtree
        )).style(|s| s.size_full().items_center().justify_center().gap(10))
    });
}
```

- Call the provider hook once per provider scope: you run the factory once, Floem provides the state through context, and disposing the providing scope disposes the state's graph, so the state leaves with the subtree. The hook returns the state. Read and write it directly from the owning view. Repeated calls in the same scope hand out clones instead of remounting.
- `use_reactive_state(|s: &S| read(s))` fetches S from context (panics with the type name when no ancestor provided it) and runs `read` in the calling view or effect. Any tracked rsconnect read in that update subscribes it through the remote, not just the reads inside that call: pull out S and read individual signals later in the same update and those subscribe too. Untracked reads don't.
- Bounds: `S: Clone + 'static`, because Floem context stores values by type. `#[reactive]` handles clone as reference-count increments. Context identifies state by type: one provider per state type per subtree, and nesting a second provider of the same type in a child scope shadows the first for that subtree.

## Gotchas

1. Register before creating state, per thread. State created earlier, or while the remote is removed, has no mirrored remote signal: reads still work but nothing subscribes. Re-adding mirrors only state created after it.
2. Keep the app's `floem` dependency inside the 0.3 range so cargo resolves one reactive runtime copy. Two copies mean thread-local mirrored remote signals that never reach the app's contexts.
3. Each mirror owns a dedicated `floem_reactive::Scope`. Disposal reclaims the signal and its subscriptions and returns the rsconnect graph to baseline (`rsconnect::count()` verifies); nothing leaks per node the way global-state mirrors can.
4. Writes from event handlers (`on_click` and friends) notify at the end of the current callback or batch, or immediately when no callback is running. No flush call is needed.
5. No executor helper ships with this crate. `rsconnect::resource` and `scoped_future` take a user-provided spawner: drive them from a Floem effect, a `floem::Timer`, or any single-threaded executor you control.
6. Handles never cross threads. Each thread registers the remote and builds its own state. The workspace README's Threads section covers the snapshot-and-rebuild pattern.