# rsconnect_vizia: LLM reference

Vizia bindings for rsconnect state. Register `VIZIA_REMOTE` with `rsconnect::add_remote`, and every rsconnect signal, computed, or reactive-struct field is mirrored into a `vizia_reactive` signal; a vizia effect that reads it through a tracked read subscribes and re-runs when the value changes.

## Facts

- Public surface: the `VIZIA_REMOTE` const (a `rsconnect::Remote`). Register with `rsconnect::add_remote`, unregister with `rsconnect::remove_remote`. Built against `vizia_reactive` 0.5. Single-threaded like rsconnect: the mirror map is thread-local, so register the remote on each thread that uses it.
- Each mirror is a `vizia_reactive::Signal<Empty>` whose `PartialEq` is always false, so every rsconnect change notifies vizia subscribers (no equality short-circuit on the mirror).
- Pair with `rsconnect_macros`' `#[reactive]` structs: every field signal is mirrored and the getters read through the mirror. Raw signals work too.

## Complete example

```rust
use rsconnect::{add_remote, run_action};
use rsconnect_macros::reactive;
use rsconnect_vizia::VIZIA_REMOTE;
use vizia_reactive::Effect;

#[reactive(counter)]
struct Counter { count: i32 }

add_remote(VIZIA_REMOTE); // register before creating state, so its signals mirror

let mut counter = counter::Reactive::new(Counter { count: 0 });

Effect::<(), _>::new({
    let counter = counter.clone();
    move |_| println!("count is {}", *counter.get_count())
});
// prints "count is 0", then re-runs on every change

run_action(|| {
    counter.change_count(|c| *c += 1);
    counter.change_count(|c| *c += 1);
});
// effect flushed once: "count is 2"
```

## Semantics

- Mirroring: `create_signal` builds a mirror at creation (an rsconnect effect that tracks the node and writes a vizia signal); disposal removes it; `remove_remote` tears every mirror down immediately.
- Subscription: tracked reads (`get`, `read`, `with`, `track`) forward via `read_signal` and subscribe the current vizia effect. Untracked reads (`peek`, `get_untracked`, `with_untracked`) do not forward, so they do not subscribe.
- Internal-read gate: `read_signal` returns early while an rsconnect effect is current (during flushes and cascades), so rsconnect-internal reads never subscribe the surrounding vizia effect. This is what keeps `run_action` inside a vizia effect from looping and stops computed-getter reads from leaking.
- Batching: `run_action` (and its alias `batch`) chains the remote's `run_action` hook (`vizia_reactive::Effect::batch`); both systems defer notifications and flush once. `untrack` chains through vizia's tracking suspension.
- Computeds: mirrored like signals. samara has no key-based computed tracking, so each computed registers a per-node tracked-read closure that the mirror effect calls.

## Gotchas

1. Register the remote before creating state: mirroring happens at `create_signal`, so nodes created earlier stay unmirrored (there is no retroactive mirror).
2. Clone reactive handles into effect closures (`counter.clone()`); they are cheap `Rc` clones that keep the graph scope alive.
3. Everything is thread-local: a remote registered on one thread does not mirror another thread's graph. Register per thread.
4. A vizia effect subscribes to rsconnect state only through tracked reads; use `untrack` or `get_untracked` to read without subscribing.
5. Disposing the rsconnect node disposes its mirror, so vizia effects stop seeing it; the graph returns to baseline.

## Tests

- Headless (default): `cargo test` runs the scenarios against the reactive mirror; no display required.
- Windowed (opt-in): `RSCONNECT_VIZIA_WINDOWED=1 cargo test --features windowed-tests` runs them in real vizia windows via winit. Each scenario is its own `harness = false` binary, so each window gets a main-thread event loop in its own process. Plain `cargo test` skips the windowed binaries and never compiles or links vizia.