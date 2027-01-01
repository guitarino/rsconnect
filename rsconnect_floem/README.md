# rsconnect_floem

This crate binds [`rsconnect`](https://github.com/guitarino/rsconnect/tree/main/README.md)'s signals-based reactive state to [Floem](https://github.com/lapce/floem) apps. Register `FLOEM_REMOTE` with `rsconnect::add_remote` once per thread, before you create any state. Every signal, computed, or reactive-struct read inside a Floem view, effect, or event handler then subscribes that context to the value. When the value changes, the view updates or the effect re-runs. You never have to write a notify call or manage a subscription.

```rust
use floem::prelude::*;
use rsconnect_floem::FLOEM_REMOTE;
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
    rsconnect::add_remote(FLOEM_REMOTE);

    let counter = counter::Reactive::new(Counter { count: 0 });

    Application::launch(move || {
        Stack::horizontal()
            .children((
                Button::new()
                    .children("Increment")
                    .on_click({
                        let mut counter = counter.clone();
                        move |_| {
                            counter.change_count(|count| *count += 1);
                        }
                    }),
                Label::new(move || {
                    // Tracked reads subscribe this label to both values.
                    format!(
                        "Count: {}, doubled: {}",
                        *counter.get_count(),
                        *counter.get_doubled()
                    )
                }),
            ))
            .style(|s| s.size_full().items_center().justify_center().gap(10))
    });
}
```

The window reads `count` and its derived value `doubled`. Clicking Increment writes `count` through rsconnect. The binding then updates each node's mirrored remote signal, a Floem signal that stands in for the node, and Floem re-renders the label once with the new values. Floem effects run synchronously at the end of the current callback or batch, or immediately when no callback is running, so the update lands without a flush call.

## Installation

```bash
cargo add rsconnect rsconnect_macros rsconnect_floem floem
```

All four crates belong in your dependencies: the macros generate code that refers to `rsconnect::*`, so the runtime crate has to be present next to them.

`rsconnect_floem` depends on `floem_reactive` only, so the library build compiles no windowing or GPU stack. Add `floem` yourself with the features your app needs. Keep your `floem` version inside the 0.3 range, or cargo resolves a second copy of the reactive runtime and the mirrored remote signals never reach your views.

## Registration

`FLOEM_REMOTE` is an rsconnect remote (see [Remotes](https://github.com/guitarino/rsconnect/tree/main/README.md#remotes-bridging-to-other-reactive-systems) in the workspace README). Register it with `rsconnect::add_remote` before you create state, on every thread that uses reactive state:

```rust
rsconnect::add_remote(FLOEM_REMOTE);
```

Every signal or computed created after the registration gets a mirrored remote signal. State you create before registering has none: reads work as ordinary rsconnect reads, but nothing subscribes. `rsconnect::remove_remote(FLOEM_REMOTE)` tears down every mirrored remote signal created while the remote was registered. State that existed at removal stays silent even after you re-add the remote; state you create afterwards mirrors like normal.

To customize when the remote's effects run, register with `rsconnect::add_remote_with_options` and a scheduler (see [Scheduling a remote's effects](https://github.com/guitarino/rsconnect/tree/main/README.md#scheduling-a-remotes-effects) in the workspace README). The binding then hands every write to a remote signal to your `RemoteScheduler` instead of applying it immediately. This includes the writes flushed at the end of an action in `rsconnect::run_action`.

The mirrored remote signals live in thread-local storage, like rsconnect's graph and Floem's runtime. Each thread registers the remote and creates its own state, and handles never cross threads.

## Subscription

Tracked reads forward through the remote: field getters like `*counter.get_count()`, derived getters like `*counter.get_doubled()`, and signal reads like `get` or `read`. Each one subscribes the current Floem context (a view update, an effect body, an event handler) to that node's mirrored remote signal. Floem re-collects dependencies on every update, so a branch that stops reading a value stops depending on it. Conditional UI subscribes to exactly what it displays.

A write notifies right away. The binding writes the node's mirrored remote signal inside rsconnect's propagation, and Floem notifies whatever subscribed: views update and effects re-run at the end of the current callback or batch, or immediately when no callback is running. Repeated writes between two runs coalesce into a single re-run, so two writes in a row deliver the final value once.

`rsconnect::run_action` batches both sides: the action runs inside one Floem batch, so every write it causes reaches subscribers as a single update with the final state.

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
// Inside a view update or effect, with the counter from the example above:
let frozen = rsconnect::untrack(|| *counter.get_count());
```

`untrack` suspends tracking in rsconnect and Floem together, through Floem's own tracking suspension. The context that reads this way never goes dirty, so UI built on it renders once and stays put.

## Reactive setup

Own a piece of state in one view and hand it to your descendants with `use_reactive_provider`:

```rust
use floem::prelude::*;
use rsconnect::ReactiveSetup;
use rsconnect_floem::{FLOEM_REMOTE, use_reactive_provider, use_reactive_state};
use rsconnect_macros::reactive;

#[reactive(counter)]
struct Counter {
    count: i32,
}

/// Consumer view: reads the provided state through `use_reactive_state`.
fn counter_label() -> impl IntoView {
    let counter = use_reactive_state(|counter: &counter::Reactive| counter.clone());
    Label::new(move || format!("Count: {}", *counter.get_count()))
}

fn main() {
    rsconnect::add_remote(FLOEM_REMOTE);

    let setup = ReactiveSetup::new(|| counter::Reactive::new(Counter { count: 0 }));

    Application::launch(move || {
        // Provider hook in the root view position: owns the state for this
        // window's subtree.
        let counter = use_reactive_provider(&setup);

        Stack::horizontal()
            .children((
                Button::new()
                    .children("Increment")
                    .on_click({
                        let mut counter = counter.clone();
                        move |_| {
                            counter.change_count(|count| *count += 1);
                        }
                    }),
                counter_label(),
            ))
            .style(|s| s.size_full().items_center().justify_center().gap(10))
    });
}
```

Call `use_reactive_provider` in the view that should own the state. You run the setup's factory once per provider scope, Floem provides the state to every descendant through context, and disposing the providing scope tears the state's graph down: signals, computeds, effects, and resources the factory created stop running and leave the graph, which `rsconnect::count()` can verify. `counter_label` is built inside the provided subtree, so its `use_reactive_state` call finds the provider through context; the label's closure then re-reads the state on every change. The hook returns the state, so read and write it directly from the owning view, as the Increment button does. The state type must be `Clone` because Floem context stores values by type. `#[reactive]` handles clone as reference-count increments.

`use_reactive_state` fetches the state from context and runs your reader on it. Any tracked rsconnect read in the calling view or effect subscribes it through the remote, not just the reads inside that call: pull out the state and read individual signals later in the same update and they subscribe too. Untracked reads opt out the same way they do everywhere else in the binding.

Context identifies state by type: one provider per state type per subtree, and nesting a second provider of the same type in a child scope shadows the first for that subtree. Plain `Context::provide` and `Context::get` still work when you only want to pass a handle around, with no ownership or disposal.

## State patterns

Reactive-struct handles are cheap `Rc` clones, and each object owns its graph scope:

- **Window state:** create the object before `launch` and clone the handle into the view's closure, as the example above does. Every clone points at one live object.
- **Shared state:** clone the handle into every view that renders it. All subscribed views and effects update when the value changes. Descendant views can receive the handle through Floem context: provide it with `Context::provide` and read it with `Context::get`, or let `use_reactive_provider` own it and `use_reactive_state` hand it out (see [Reactive setup](#reactive-setup)).
- **Disposal:** dropping the last handle disposes the object's scope and tears down its mirrored remote signals. The rsconnect graph returns to its baseline, which `rsconnect::count()` can verify. Disposing a provider scope does the same for everything its factory mounted.

## Tests

The integration tests in [`tests/`](https://github.com/guitarino/rsconnect/tree/main/rsconnect_floem/tests) compile into one suite binary, `00_run_suite`, whose runner spawns a fresh process per scenario so nothing leaks between them. They run under two bootstraps:

- **Headless (default):** `cargo test -p rsconnect_floem` runs the scenarios against Floem's synchronous effect model, with no window and no event loop.
- **Windowed (opt-in):** `RSCONNECT_FLOEM_WINDOWED=1 cargo test -p rsconnect_floem --features windowed-tests` runs the same scenarios in real windows, paced by timers so you can watch each change land on screen. Both gates are required so plain `cargo test` never touches the GUI stack.

## Documentation

The crate docs generated from [`src/lib.rs`](https://github.com/guitarino/rsconnect/tree/main/rsconnect_floem/src/lib.rs) cover the public items and the subscription behavior; [`llm-reference.md`](llm-reference.md) is the compact agent-facing summary. `cargo doc -p rsconnect_floem --open` builds the docs. This crate is part of the [`rsconnect`](https://github.com/guitarino/rsconnect/tree/main/README.md) workspace.