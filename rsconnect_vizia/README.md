# rsconnect_vizia

Vizia bindings for [`rsconnect`](https://github.com/guitarino/rsconnect/tree/main/README.md)'s signals-based reactive state: register `VIZIA_REMOTE` once, and every signal, computed, or reactive struct field you create is mirrored into [`vizia_reactive`](https://crates.io/crates/vizia_reactive). A vizia effect that reads rsconnect state through a tracked read subscribes to it and re-runs when the value changes.

```rust
use rsconnect::{add_remote, run_action};
use rsconnect_macros::reactive;
use rsconnect_vizia::VIZIA_REMOTE;
use vizia_reactive::Effect;

#[reactive(counter)]
struct Counter {
    count: i32,
}

// Register before creating state, so its signals get mirrored.
add_remote(VIZIA_REMOTE);

let mut counter = counter::Reactive::new(Counter { count: 0 });

// Tracked read: the vizia effect subscribes to `count` and re-runs on change.
Effect::<(), _>::new({
    let counter = counter.clone();
    move |_| println!("count is {}", *counter.get_count())
});
// LOGS: count is 0

run_action(|| {
    counter.change_count(|count| *count += 1);
    counter.change_count(|count| *count += 1);
});
// LOGS: count is 2 (both writes flush once, on both sides)
```

## How it works

The remote keeps a per-thread map from rsconnect node keys to mirrored vizia signals. Each mirror is an rsconnect effect that tracks the original node and writes into the vizia signal, so vizia effects reading the mirror re-run when the rsconnect value changes. Computeds are mirrored too, and the reads inside their getters stay inside rsconnect: they never leak a subscription into the surrounding vizia effect.

## Subscription rules

- **Tracked reads subscribe:** `get`, `read`, `with`, and `track` on a signal or computed forward to the mirror, so the current vizia effect re-runs when the value changes.
- **Untracked reads opt out:** `peek`, `get_untracked`, and `with_untracked` do not subscribe, the same way `rsconnect::untrack` does.
- **Internal reads are gated:** reads performed by rsconnect's own effects, during flushes and cascades, never subscribe the surrounding vizia effect. A vizia effect that mutates state inside `run_action` therefore does not re-run in a loop.
- **Batching is shared:** `run_action` (and its alias `batch`) wraps both systems in one transaction, and effects on either side flush once with a consistent state. `untrack` suspends tracking in both as well.

## Lifecycle

Mirrors live and die with their nodes: disposing an rsconnect signal or computed removes its mirror, and the graph returns to its baseline. `remove_remote(VIZIA_REMOTE)` unregisters the remote and tears down every existing mirror immediately; adding it again resumes mirroring. Everything is thread-local, matching rsconnect's single-threaded graph, so register the remote on each thread that uses it.

## Tests

The integration tests in [`tests/`](https://github.com/guitarino/rsconnect/tree/main/rsconnect_vizia/tests) run under two bootstraps:

- **Headless (default):** `cargo test` runs the scenarios against the reactive mirror with no display required, exercising rsconnect-to-vizia propagation without opening a window.
- **Windowed (opt-in):** `cargo test --features windowed-tests` with `RSCONNECT_VIZIA_WINDOWED=1` runs them in real vizia windows through the native winit backend. Both gates are required so plain `cargo test` never compiles or links vizia.