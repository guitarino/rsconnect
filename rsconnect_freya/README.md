# rsconnect_freya

This crate binds [`rsconnect`](https://github.com/guitarino/rsconnect/tree/main/README.md)'s signals-based reactive state to [Freya](https://github.com/freya-rs/freya) apps. Register `FREYA_REMOTE` with `rsconnect::add_remote` once per thread, before you create any state. Every signal, computed, or reactive-struct read inside a Freya component render, effect, or task then subscribes that context to the value. When the value changes, the component re-renders or the effect re-runs. You never have to write a notify call or manage a subscription.

```rust
use freya::prelude::*;
use rsconnect_freya::FREYA_REMOTE;
use rsconnect_macros::{reactive, reactive_derived};

#[reactive(counter, counter_derived)]
struct Counter {
    count: i32,
}

#[reactive_derived(counter_derived, counter)]
trait CounterDerived {
    fn doubled(&self) -> i32 {
        *self.get_count() * 2
    }
}

fn main() {
    // Register before creating any rsconnect state, on every thread that uses it.
    rsconnect::add_remote(FREYA_REMOTE);

    let counter = counter::Reactive::new(Counter { count: 0 });

    launch(LaunchConfig::new().with_window(WindowConfig::new(move || {
        // Tracked reads subscribe this render to both values.
        let count = *counter.get_count();
        let doubled = *counter.get_doubled();

        rect()
            .padding(24.0)
            .child(label().text(format!("Count: {count}")))
            .child(label().text(format!("Doubled: {doubled}")))
            .child(
                Button::new()
                    .on_press({
                        let mut counter = counter.clone();
                        move |_| {
                            counter.change_count(|count| *count += 1);
                        }
                    })
                    .child("Increment"),
            )
    })));
}
```

The window reads `count` and its derived value `doubled`. Clicking Increment writes `count` through rsconnect. The binding then updates each node's mirrored remote signal, a Freya state that stands in for the node, and Freya re-renders the window once with the new values.

## Installation

```bash
cargo add rsconnect rsconnect_macros rsconnect_freya freya
```

All four crates belong in your dependencies: the macros generate code that refers to `rsconnect::*`, so the runtime crate has to be present next to them.

`rsconnect_freya` depends on Freya with default features off, so add `freya` yourself with the features your app needs (its defaults give you windows and GPU rendering). Keep your `freya` version inside the 0.5 range, or cargo resolves a second copy and the mirrored remote signals never reach your components.

## Registration

`FREYA_REMOTE` is an rsconnect remote (see [Remotes](https://github.com/guitarino/rsconnect/tree/main/README.md#remotes-bridging-to-other-reactive-systems) in the workspace README). Register it with `rsconnect::add_remote` before you create state, on every thread that uses reactive state:

```rust
rsconnect::add_remote(FREYA_REMOTE);
```

Every signal or computed created after the registration gets a mirrored remote signal. State you create before registering has none: reads work as ordinary rsconnect reads, but nothing subscribes. `rsconnect::remove_remote(FREYA_REMOTE)` tears down every mirrored remote signal created while the remote was registered. Re-adding it resumes mirroring for state you create afterwards.

To customize when the remote's effects run, register with `rsconnect::add_remote_with_options` and a scheduler (see [Scheduling a remote's effects](https://github.com/guitarino/rsconnect/tree/main/README.md#scheduling-a-remotes-effects) in the workspace README). The binding then hands every write to a remote signal to your `RemoteScheduler` instead of applying it immediately. This includes the writes flushed at the end of an action in `rsconnect::run_action`.

The mirrored remote signals live in thread-local storage, like rsconnect's graph and Freya's runtime. Each thread registers the remote and creates its own state, and handles never cross threads.

## Subscription

Tracked reads forward through the remote: field getters like `*counter.get_count()`, derived getters like `*counter.get_doubled()`, and signal reads like `get` or `read`. Each one subscribes the current Freya context (a component render, an effect body, a task) to that node's mirrored remote signal. Freya re-collects dependencies on every render, so a branch that stops reading a value stops depending on it. Conditional UI subscribes to exactly what it displays.

A write notifies right away. The binding writes the node's mirrored remote signal inside rsconnect's propagation, and every subscribed context gets notified: component renders re-render, and global and component effects re-run on the next task poll. Repeated notifications between two polls coalesce into a single re-run, so two writes in a row deliver the final value once.

`rsconnect::run_action` batches both sides: writes to mirrored remote signals wait until the outermost action completes, and subscribers flush once with the final state.

```rust
// With a mutable handle to the counter from the example above:
rsconnect::run_action(|| {
    counter.change_count(|count| *count = 1);
    counter.change_count(|count| *count = 2);
});
// Subscribers re-run once, seeing 2.
```

## Opting out of tracking

Some reads shouldn't subscribe. The signal-level untracked variants (`peek`, `get_untracked`, `with_untracked`) never reach the remote, so they subscribe nothing on either side. For reads through a reactive struct, wrap them in `rsconnect::untrack`:

```rust
// Inside a render body or effect, with the counter from the example above:
let frozen = untrack(|| *counter.get_count());
```

`untrack` suspends tracking in rsconnect and Freya together. The context that reads this way never goes dirty, so UI built on it renders once and stays put.

## Reactive setup

Own a piece of state in one component and hand it to your descendants with `use_reactive_provider`:

```rust
use freya::prelude::*;
use rsconnect::ReactiveSetup;
use rsconnect_freya::{FREYA_REMOTE, use_reactive_provider, use_reactive_state};
use rsconnect_macros::reactive;

#[reactive(counter)]
struct Counter {
    count: i32,
}

#[derive(PartialEq)]
struct CounterLabel;

impl Component for CounterLabel {
    fn render(&self) -> impl IntoElement {
        // Any tracked rsconnect read in this render subscribes the component,
        // inside the call or after it.
        let counter = use_reactive_state::<counter::Reactive, _>(|counter| counter.clone());
        label().text(format!("Count: {}", *counter.get_count()))
    }
}

fn main() {
    rsconnect::add_remote(FREYA_REMOTE);

    let setup = ReactiveSetup::new(|| counter::Reactive::new(Counter { count: 0 }));

    launch(LaunchConfig::new().with_window(WindowConfig::new(move || {
        // You own the state for this window: Freya creates it once,
        // provides it to descendants, and disposes it when the window
        // closes.
        let counter = use_reactive_provider(&setup);
        rect()
            .child(CounterLabel)
            .child(
                Button::new()
                    .on_press({
                        let mut counter = counter.clone();
                        move |_| {
                            counter.change_count(|count| *count += 1);
                        }
                    })
                    .child("Increment"),
            )
    })));
}
```

Call `use_reactive_provider` in the component that should own the state. You run the setup's factory once per component instance, Freya provides the state to every descendant through context, and unmounting the component disposes its scope: signals, computeds, effects, and resources the factory created stop running and leave the graph, which `rsconnect::count()` can verify. The hook returns the state, so read and write it directly from the owning component, as the Increment button does. The state type must be `Clone` because Freya context stores values by type. `#[reactive]` handles clone as reference-count increments.

`use_reactive_state` fetches the state from context and runs your reader on it during render. Any tracked rsconnect read in that render subscribes the component through the remote, not just the reads inside that call: pull out the state and read individual signals later in the same render and they subscribe too. `CounterLabel` re-renders when `count` changes. Untracked reads opt out the same way they do everywhere else in the binding.

Context identifies state by type: one provider per state type per component tree, and nesting a second provider of the same type shadows the first for its subtree. Plain `use_provide_context` and `use_consume` still work when you only want to pass a handle around, with no ownership or disposal (see State patterns below).

## State patterns

Reactive-struct handles are cheap `Rc` clones, and each object owns its graph scope:

- **Window state:** create the object before `launch` and clone the handle into the window's closure, as the example above does. Every clone points at one live object.
- **Shared state:** clone the handle into every component that renders it. All subscribed renders, effects, and tasks update when the value changes. Child components can receive the handle through Freya context: provide it with `use_provide_context` and read it with `use_consume::<counter::Reactive>()`, or let `use_reactive_provider` own it and `use_reactive_state` hand it out (see [Reactive setup](#reactive-setup)).
- **Disposal:** dropping the last handle disposes the object's scope and tears down its mirrored remote signals. The rsconnect graph returns to its baseline, which `rsconnect::count()` can verify.

## Tests

The integration tests in [`tests/`](https://github.com/guitarino/rsconnect/tree/main/rsconnect_freya/tests) compile into one suite binary, `00_run_suite`, whose runner spawns a fresh process per scenario so nothing leaks between them. They run under two bootstraps:

- **Headless (default):** `cargo test` runs the scenarios against a harness that drives Freya's global tasks directly, with no window and no GPU.
- **Windowed (opt-in):** `RSCONNECT_FREYA_WINDOWED=1 cargo test -p rsconnect_freya --features windowed-tests -- --test-threads=1` runs the same scenarios in real windows through winit, so you can watch each change land on screen. Both gates are required so plain `cargo test` never touches native code.

## Documentation

The crate docs generated from [`src/lib.rs`](https://github.com/guitarino/rsconnect/tree/main/rsconnect_freya/src/lib.rs) cover the public item and the subscription behavior. `cargo doc -p rsconnect_freya --open` builds them. This crate is part of the [`rsconnect`](https://github.com/guitarino/rsconnect/tree/main/README.md) workspace.