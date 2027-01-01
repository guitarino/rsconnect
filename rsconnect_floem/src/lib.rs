//! # rsconnect_floem
//!
//! Floem bindings for [`rsconnect`](https://github.com/guitarino/rsconnect/tree/main/README.md)'s signals-based reactive state. Register
//! [`FLOEM_REMOTE`] with [`rsconnect::add_remote`] before you create any
//! state, on every thread that uses reactive state. Every signal, computed, or
//! `#[reactive]` struct read inside a Floem view closure, effect, or event
//! handler subscribes that context to the value. When the value changes, the
//! view updates or the effect re-runs. You never have to write a notify call or
//! manage a subscription by hand. Reads and writes stay ordinary rsconnect
//! calls.
//!
//! The example below is the full app from the crate README. This crate's
//! `floem` dependency is optional, so cargo does not compile this block as a
//! doctest; the windowed integration tier builds this same view shape in a
//! real window (scenario `t_07`).
//!
//! ```rust,ignore
//! use floem::prelude::*;
//! use rsconnect_floem::FLOEM_REMOTE;
//! use rsconnect_macros::{reactive, reactive_derived};
//!
//! #[reactive(counter, counter_derived)]
//! struct Counter {
//!     count: i32,
//! }
//!
//! #[reactive_derived(counter_derived, counter)]
//! trait CounterDerived {
//!     fn doubled(&self) -> i32 {
//!         *self.get_count() * 2
//!     }
//! }
//!
//! fn main() {
//!     // Register before creating any rsconnect state, on every thread that uses it.
//!     rsconnect::add_remote(FLOEM_REMOTE);
//!
//!     let counter = counter::Reactive::new(Counter { count: 0 });
//!
//!     Application::launch(move || {
//!         Stack::horizontal()
//!             .children((
//!                 Button::new()
//!                     .children("Increment")
//!                     .on_click({
//!                         let mut counter = counter.clone();
//!                         move |_| {
//!                             counter.change_count(|count| *count += 1);
//!                         }
//!                     }),
//!                 Label::new(move || {
//!                     // Tracked reads subscribe this label to both values.
//!                     format!(
//!                         "Count: {}, doubled: {}",
//!                         *counter.get_count(),
//!                         *counter.get_doubled()
//!                     )
//!                 }),
//!             ))
//!             .style(|s| s.size_full().items_center().justify_center().gap(10))
//!     });
//! }
//! ```
//!
//! The window reads `count` and its derived value `doubled`. Clicking Increment
//! writes `count` through rsconnect. The binding then updates each node's
//! mirrored remote signal, a unit-payload Floem [`RwSignal`](floem_reactive::RwSignal)
//! standing in for the node, and Floem re-renders the label once with the new
//! values. Views update and effects re-run at the end of the current callback
//! or batch, or immediately when no callback is running, so repeated writes
//! between two runs coalesce into a single re-run with the final value.
//! `rsconnect::run_action` wraps the action in one Floem batch: every write
//! it causes lands as a single update, so subscribers run once with the final
//! state.
//!
//! Tracked reads forward through the remote, so they subscribe. Untracked reads
//! (`peek`, `get_untracked`, and reads inside [`rsconnect::untrack`]) opt out.
//!
//! For state shared down a view hierarchy, [`use_reactive_provider`] mounts a
//! [`rsconnect::ReactiveSetup`]'s state and provides it for the current scope's
//! subtree; [`use_reactive_state`] reads slices of it in descendants,
//! subscribing them like any other tracked read. Disposing the providing scope
//! tears the state's whole graph down.
//!
//! See the [crate README](https://github.com/guitarino/rsconnect/tree/main/rsconnect_floem/README.md)
//! for installation and the subscription details.

use std::{
    cell::{Cell, RefCell},
    collections::{HashMap, HashSet},
    panic::{AssertUnwindSafe, catch_unwind, resume_unwind},
};

use floem_reactive::{Effect, ReadSignal, Scope, SignalTrack, SignalUpdate, WriteSignal};
use rsconnect::{NodeKey, with_remote_options};

mod setup;

pub use setup::{use_reactive_provider, use_reactive_state};

/// One rsconnect node's mirror: the Floem signal subscribers watch, the
/// rsconnect effect that keeps it current, and the two scopes that own them.
#[derive(Clone, Copy)]
struct Mirror {
    /// Subscribers attach here through tracked reads.
    read: ReadSignal<()>,
    /// The mirror effect's node key, registered in [`MIRROR_EFFECTS`] so
    /// `read_signal` can tell the mirror's own reads apart from a user
    /// rsconnect effect's.
    effect_key: NodeKey,
    /// Owns the mirror signal. Disposing it kills the signal, and Floem
    /// disposes every effect still subscribed to it.
    floem_scope: floem_reactive::Scope,
    /// Owns the mirror effect. Disposing it stops the effect.
    rsconnect_scope: rsconnect::Scope,
}

thread_local! {
    /// Mirrors by rsconnect node key.
    static MIRRORS: RefCell<HashMap<NodeKey, Mirror>> = RefCell::new(HashMap::new());

    /// Depth of mirror-effect internal reads. While nonzero, `read_signal`
    /// forwards nothing: the read belongs to the rsconnect graph, not to any
    /// surrounding Floem context.
    static INTERNAL_READ_DEPTH: Cell<usize> = const { Cell::new(0) };

    /// Keys of the mirror effects this remote owns.
    static MIRROR_EFFECTS: RefCell<HashSet<NodeKey>> = RefCell::new(HashSet::new());
}

/// Marks the window in which a mirror effect performs its internal read of
/// the source node. Reads made there — including anything they run inline,
/// such as a computed getter — belong to the rsconnect graph and must not
/// subscribe any surrounding Floem context. The drop guard restores the
/// depth on every path, panic included.
struct InternalRead;

impl InternalRead {
    fn enter() -> Self {
        let _ = INTERNAL_READ_DEPTH.try_with(|depth| depth.set(depth.get() + 1));
        Self
    }
}

impl Drop for InternalRead {
    fn drop(&mut self) {
        let _ = INTERNAL_READ_DEPTH.try_with(|depth| depth.set(depth.get() - 1));
    }
}

/// Write one node's remote signal: through the registration's scheduler when
/// one is configured, immediately otherwise. Plain writes and the
/// end-of-action flush both go through here, so a configured scheduler runs
/// every update exactly once.
fn write_remote_signal(write: WriteSignal<()>) {
    let scheduled = with_remote_options(&FLOEM_REMOTE, |options| {
        if let Some(scheduler) = options.and_then(|options| options.scheduler.as_ref()) {
            scheduler.schedule(Box::new(move || write.set(())));
            true
        } else {
            false
        }
    });
    if !scheduled {
        write.set(());
    }
}

fn create_signal(key: NodeKey) {
    // The mirror effect runs immediately below, and a computed getter can
    // run user code that creates or disposes nodes: either can re-enter these
    // hooks. Build everything outside any map borrow so re-entrancy never
    // borrows the mirrors map twice.
    let already = MIRRORS.try_with(|mirrors| mirrors.borrow().contains_key(&key));
    if already.unwrap_or(false) {
        return;
    }
    //
    // The mirror is a unit-payload signal: Floem notifies subscribers on
    // every write regardless of the value, so the payload carries change
    // only. The value readers need comes from rsconnect itself.
    let floem_scope = Scope::new();
    let (read, write) = floem_scope.create_signal(());
    let (mirror_effect, rsconnect_scope) = rsconnect::scope_with(move || {
        rsconnect::effect(move || {
            // The internal read belongs to the rsconnect graph: mark the
            // window so `read_signal` does not subscribe a surrounding Floem
            // context on this effect's behalf.
            {
                let _internal = InternalRead::enter();
                // Track the original node: this effect re-runs whenever it
                // changes.
                rsconnect::read_signal_by_key(key);
            }
            // The value readers need comes from rsconnect itself, so the
            // write carries change only. Under `run_action` this happens
            // inside the action's Floem batch, and the writes coalesce there.
            write_remote_signal(write);
        })
    });
    // Register the effect key before anything can read through it: the gate
    // in `read_signal` tells the mirror's own reads apart from a user
    // rsconnect effect's by this membership.
    let _ = MIRROR_EFFECTS.try_with(|effects| {
        effects.borrow_mut().insert(mirror_effect.key());
    });
    // try_with: remote hooks must survive thread-local destruction ordering
    // at thread exit, where this map may already be gone.
    let _ = MIRRORS.try_with(|mirrors| {
        mirrors.borrow_mut().entry(key).or_insert(Mirror {
            read,
            effect_key: mirror_effect.key(),
            floem_scope,
            rsconnect_scope,
        });
    });
}

fn read_signal(key: NodeKey) {
    // Two kinds of read must not subscribe the surrounding Floem context:
    //
    // - The mirror effect's own internal read of its node, and anything it
    //   runs inline (a computed getter, say): `InternalRead` marks that
    //   window.
    // - Reads made by an rsconnect effect this remote does not own — a
    //   user-created effect re-running inside propagation. Its reads belong
    //   to it; subscribing whatever Floem context happens to be on the stack
    //   would make that context re-run on changes it never read, and loop
    //   forever when its body writes again.
    //
    // Everything else forwards. That includes a Floem effect re-running
    // synchronously inside a mirror's write phase: the current rsconnect
    // effect there is the mirror itself, which is registered, so the read
    // subscribes and the effect keeps its dependency list intact.
    let internal = INTERNAL_READ_DEPTH
        .try_with(|depth| depth.get())
        .unwrap_or(0)
        > 0
        || rsconnect::current_effect().is_some_and(|effect| {
            !MIRROR_EFFECTS
                .try_with(|effects| effects.borrow().contains(&effect.key()))
                .unwrap_or(false)
        });
    if internal {
        return;
    }
    let _ = MIRRORS.try_with(|mirrors| {
        if let Some(mirror) = mirrors.borrow().get(&key) {
            // Subscribes the current Floem effect (if any) to the mirror.
            // The value itself is read from rsconnect by the caller, so the
            // mirror's payload is never used.
            mirror.read.track();
        }
    });
}

fn remove_signal(key: NodeKey) {
    // Take the entry out before disposing: disposal re-enters these hooks.
    let mirror = MIRRORS
        .try_with(|mirrors| mirrors.borrow_mut().remove(&key))
        .ok()
        .flatten();
    if let Some(mirror) = mirror {
        let _ = MIRROR_EFFECTS.try_with(|effects| {
            effects.borrow_mut().remove(&mirror.effect_key);
        });
        // Stop the producer first, then destroy the channel: disposing the
        // rsconnect scope kills the mirror effect, and disposing the Floem
        // scope kills the mirror signal. Floem's signal disposal cleans up
        // every effect still subscribed to it, the same as when you dispose
        // one of Floem's own signals.
        mirror.rsconnect_scope.dispose();
        mirror.floem_scope.dispose();
    }
}

fn on_remote_cleanup() {
    let _ = MIRROR_EFFECTS.try_with(|effects| effects.borrow_mut().clear());
    // Take every mirror out first and dispose outside the borrow: disposal
    // re-enters the map, and rsconnect won't call back into this remote
    // after removal.
    let mirrors: Vec<Mirror> = MIRRORS
        .try_with(|mirrors| {
            mirrors
                .borrow_mut()
                .drain()
                .map(|(_, mirror)| mirror)
                .collect()
        })
        .unwrap_or_default();
    for mirror in mirrors {
        mirror.rsconnect_scope.dispose();
        mirror.floem_scope.dispose();
    }
}

fn untrack(f: &dyn Fn()) {
    // Floem suspends tracking by clearing the current effect for the
    // duration of the call, so every read inside subscribes nothing: rsconnect
    // reads find no Floem effect to subscribe through the mirror, and Floem
    // reads find none to subscribe directly. A panic restores the previous
    // effect, because Floem's untrack restores it through a drop guard.
    Effect::untrack(f);
}

fn run_action(f: &dyn Fn()) {
    // Floem's batch holds writes: the effects a write queues run once, with
    // every write applied, when the outermost batch ends. rsconnect flushes
    // the mirror effects at the action's end, inside this batch, so all of
    // the action's writes coalesce into one subscriber pass with no
    // bookkeeping of our own.
    //
    // The panic is caught inside the batch on purpose: floem runs nothing
    // when a panic unwinds out of a batch, deferring its queue to the next
    // flush, but a batch whose closure returns normally flushes even when
    // something inside panicked and was caught. Catching here keeps the
    // guarantee that changes committed before a panic still reach
    // subscribers; the payload is re-raised once the batch has flushed.
    let outcome: RefCell<Option<Result<(), Box<dyn std::any::Any + Send>>>> = RefCell::new(None);
    Effect::batch(|| {
        *outcome.borrow_mut() = Some(catch_unwind(AssertUnwindSafe(f)));
    });
    if let Some(Err(payload)) = outcome.into_inner() {
        resume_unwind(payload);
    }
}

/// The Floem remote: gives every rsconnect signal and computed a mirrored
/// remote signal, a Floem `RwSignal<()>` standing in for the node. It chains
/// `untrack` and `run_action` through Floem's tracking suspension and
/// batching. Register it with [`rsconnect::add_remote`] before you create
/// state, on every thread that uses reactive state.
/// [`rsconnect::remove_remote`] tears down the mirrored remote signals created
/// while it was registered. Registering with [`rsconnect::add_remote_with_options`]
/// and a [`rsconnect::RemoteScheduler`] instead lets you decide when the
/// remote's effects run.
///
/// The mirrors live in thread-local storage, like rsconnect's graph and
/// Floem's runtime, and handles are neither `Send` nor `Sync`: every thread
/// registers the remote and creates its own state. In an app, create state on
/// the thread that runs the event loop, because Floem's unsync signals belong
/// to that thread.
pub const FLOEM_REMOTE: rsconnect::Remote = rsconnect::Remote {
    create_signal,
    read_signal,
    remove_signal,
    untrack,
    run_action,
    on_remote_cleanup,
};

#[cfg(test)]
mod tests {
    //! Adversarial tests for the remote contract.
    //!
    //! Most tests build state with `#[reactive]` / `#[reactive_derived]`, the
    //! same API app code uses. A few contract tests construct raw signals
    //! instead, because the hooks they exercise speak in node keys and the
    //! macro-generated handles do not expose one; `rsconnect_freya`'s own unit
    //! tests draw the same line.
    //!
    //! Every test runs on its own thread with its own thread-local state, so
    //! the mirrors, batch depth and pending writes never interfere.

    use std::{
        cell::{Cell, RefCell},
        panic::{AssertUnwindSafe, catch_unwind},
        rc::Rc,
    };

    use floem_reactive::{Effect, RwSignal, SignalGet, SignalUpdate};
    use rsconnect_macros::{reactive, reactive_derived};

    use super::{FLOEM_REMOTE, MIRRORS, NodeKey};

    #[reactive(counter)]
    struct Counter {
        count: i32,
    }

    #[reactive(pair)]
    struct Pair {
        a: i32,
        b: i32,
    }

    #[reactive(boxed, boxed_derived)]
    struct Boxed {
        width: i32,
    }

    #[reactive_derived(boxed_derived, boxed)]
    trait BoxedDerived {
        fn area(&self) -> i32 {
            *self.get_width() * 2
        }
    }

    #[reactive(probe, probe_derived)]
    struct Probe {
        seed: i32,
    }

    #[reactive_derived(probe_derived, probe)]
    trait ProbeDerived {
        fn doubled(&self) -> i32 {
            // User code inside a getter: a fresh signal, read, disposed —
            // while the mirror's internal read of this computed is running.
            let seed = *self.get_seed();
            let (tmp, tmp_scope) = rsconnect::scope_with(move || rsconnect::signal(seed));
            let value = tmp.get();
            tmp_scope.dispose();
            value * 2
        }
    }

    /// Registers the remote for the current thread and tears every mirror down
    /// when the test ends. Declare it first in a test so reactive state drops
    /// before the mirrors go away.
    struct Harness;

    impl Harness {
        fn new() -> Self {
            Self::with_options(rsconnect::RemoteOptions::default())
        }

        fn with_options(options: rsconnect::RemoteOptions) -> Self {
            rsconnect::add_remote_with_options(FLOEM_REMOTE, options);
            Self
        }
    }

    impl Drop for Harness {
        fn drop(&mut self) {
            rsconnect::remove_remote(FLOEM_REMOTE);
        }
    }

    fn mirror_count() -> usize {
        MIRRORS.with(|mirrors| mirrors.borrow().len())
    }

    #[test]
    fn write_propagates_to_floem_effect() {
        let _harness = Harness::new();
        let mut counter = counter::Reactive::new(Counter { count: 0 });
        let seen = Rc::new(RefCell::new(Vec::new()));
        Effect::new({
            let counter = counter.clone();
            let log = seen.clone();
            move |_| log.borrow_mut().push(*counter.get_count())
        });

        counter.change_count(|count| *count = 1);
        counter.change_count(|count| *count += 1);

        assert_eq!(*seen.borrow(), vec![0, 1, 2]);
    }

    #[test]
    fn floem_batch_coalesces_mirror_writes() {
        let _harness = Harness::new();
        let mut counter = counter::Reactive::new(Counter { count: 0 });
        let seen = Rc::new(RefCell::new(Vec::new()));
        Effect::new({
            let counter = counter.clone();
            let log = seen.clone();
            move |_| log.borrow_mut().push(*counter.get_count())
        });

        Effect::batch(|| {
            counter.change_count(|count| *count = 1);
            counter.change_count(|count| *count += 1);
        });

        // One re-run at the end of the batch, with the final value.
        assert_eq!(*seen.borrow(), vec![0, 2]);
    }

    #[test]
    fn run_action_flushes_once_with_final_state() {
        let _harness = Harness::new();
        let mut counter = counter::Reactive::new(Counter { count: 0 });
        let seen = Rc::new(RefCell::new(Vec::new()));
        Effect::new({
            let counter = counter.clone();
            let log = seen.clone();
            move |_| log.borrow_mut().push(*counter.get_count())
        });

        rsconnect::run_action(|| {
            counter.change_count(|count| *count = 1);
            counter.change_count(|count| *count += 1);
        });

        // The action's batch end ran the queue once, with the final value.
        assert_eq!(*seen.borrow(), vec![0, 2]);
    }

    #[test]
    fn nested_run_action_defers_until_outermost() {
        let _harness = Harness::new();
        // Raw signal: both action closures need a `Copy` handle to touch the
        // node.
        let sig = rsconnect::signal(0);
        let seen = Rc::new(RefCell::new(Vec::new()));
        Effect::new({
            let log = seen.clone();
            move |_| log.borrow_mut().push(sig.get())
        });

        (FLOEM_REMOTE.run_action)(&|| {
            (FLOEM_REMOTE.run_action)(&|| {
                sig.set(7);
                // Queued, not applied: the batch has not ended.
                assert_eq!(*seen.borrow(), vec![0]);
            });
            // The inner action ended, but its batch nested inside the outer
            // one, so the queue still waits.
            assert_eq!(*seen.borrow(), vec![0]);
        });

        // The outermost batch end runs the queue once, with the final value.
        assert_eq!(*seen.borrow(), vec![0, 7]);
    }

    #[test]
    fn read_inside_rsconnect_untrack_does_not_subscribe() {
        let _harness = Harness::new();
        let mut pair = pair::Reactive::new(Pair { a: 0, b: 0 });
        let runs = Rc::new(Cell::new(0usize));
        Effect::new({
            let pair = pair.clone();
            let runs = runs.clone();
            move |_| {
                // Untracked read of `a`: subscribes nothing.
                rsconnect::untrack(|| *pair.get_a());
                // Tracked read of `b`: subscribes.
                let _ = *pair.get_b();
                runs.set(runs.get() + 1);
            }
        });

        pair.change_a(|a| *a = 1);
        assert_eq!(runs.get(), 1);

        pair.change_b(|b| *b = 1);
        assert_eq!(runs.get(), 2);
    }

    #[test]
    fn floem_read_inside_rsconnect_untrack_does_not_subscribe() {
        let _harness = Harness::new();
        let floem_signal = RwSignal::new(0);
        let untracked_runs = Rc::new(Cell::new(0usize));
        let tracked_runs = Rc::new(Cell::new(0usize));
        Effect::new({
            let runs = untracked_runs.clone();
            move |_| {
                // Suspended in both systems: this read subscribes nothing.
                rsconnect::untrack(|| floem_signal.get());
                runs.set(runs.get() + 1);
            }
        });
        Effect::new({
            let runs = tracked_runs.clone();
            move |_| {
                // Control: the same read without untrack subscribes.
                let _ = floem_signal.get();
                runs.set(runs.get() + 1);
            }
        });

        floem_signal.set(1);

        assert_eq!(untracked_runs.get(), 1);
        assert_eq!(tracked_runs.get(), 2);
    }

    #[test]
    fn untrack_panic_restores_tracking_and_reraises() {
        let _harness = Harness::new();
        let mut counter = counter::Reactive::new(Counter { count: 0 });

        let outcome = catch_unwind(AssertUnwindSafe(|| {
            rsconnect::untrack(|| panic!("boom"));
        }));
        assert!(
            matches!(&outcome, Err(payload) if payload.downcast_ref::<&str>() == Some(&"boom"))
        );

        // Floem's tracking suspension was restored by its drop guard, so a new
        // effect still subscribes and re-runs normally.
        let seen = Rc::new(RefCell::new(Vec::new()));
        Effect::new({
            let counter = counter.clone();
            let log = seen.clone();
            move |_| log.borrow_mut().push(*counter.get_count())
        });
        counter.change_count(|count| *count += 1);
        assert_eq!(*seen.borrow(), vec![0, 1]);
    }

    #[test]
    fn run_action_panic_delivers_committed_changes_and_reraises() {
        let _harness = Harness::new();
        let mut counter = counter::Reactive::new(Counter { count: 0 });
        let seen = Rc::new(RefCell::new(Vec::new()));
        Effect::new({
            let counter = counter.clone();
            let log = seen.clone();
            move |_| log.borrow_mut().push(*counter.get_count())
        });

        let outcome = catch_unwind(AssertUnwindSafe(|| {
            rsconnect::run_action(|| {
                counter.change_count(|count| *count = 3);
                panic!("boom");
            });
        }));
        assert!(
            matches!(&outcome, Err(payload) if payload.downcast_ref::<&str>() == Some(&"boom"))
        );

        // The committed write still reached subscribers: the panic was caught
        // inside the batch, so the batch flushed as usual before the payload
        // was re-raised.
        assert_eq!(*seen.borrow(), vec![0, 3]);

        // ...and later writes apply immediately again.
        counter.change_count(|count| *count += 1);
        assert_eq!(*seen.borrow(), vec![0, 3, 4]);
    }

    #[test]
    fn nested_run_action_inner_panic_flushes_at_outer_end() {
        let _harness = Harness::new();
        // Raw signal: the direct hook calls take `&dyn Fn()` closures, which
        // need `Copy` handles to touch the node.
        let sig = rsconnect::signal(0);
        let seen = Rc::new(RefCell::new(Vec::new()));
        Effect::new({
            let log = seen.clone();
            move |_| log.borrow_mut().push(sig.get())
        });

        // Direct hook calls on both levels: this test pins the hook's own
        // nesting and panic semantics, without samara's batch deferring the
        // propagation until the outer action's end.
        (FLOEM_REMOTE.run_action)(&|| {
            let outcome = catch_unwind(AssertUnwindSafe(|| {
                (FLOEM_REMOTE.run_action)(&|| {
                    sig.set(3);
                    panic!("inner");
                });
            }));
            assert!(outcome.is_err());

            // The inner batch ended, but its queue waits for the outermost
            // batch: nothing applied yet.
            assert_eq!(*seen.borrow(), vec![0]);
        });

        // The outermost batch end delivered the write the inner panic left
        // behind.
        assert_eq!(*seen.borrow(), vec![0, 3]);
    }

    #[test]
    fn internal_rsconnect_reads_do_not_leak_subscriptions() {
        let _harness = Harness::new();
        let mut a = counter::Reactive::new(Counter { count: 0 });
        let mut b = counter::Reactive::new(Counter { count: 100 });

        // An rsconnect effect reading `b`: its reads belong to it, not to any
        // Floem context on the stack. Keep the handle so the effect lives.
        let b_reader = b.clone();
        let _keeper = rsconnect::effect(move || {
            let _ = *b_reader.get_count();
        });

        let runs = Rc::new(Cell::new(0usize));
        Effect::new({
            let a = a.clone();
            let runs = runs.clone();
            move |_| {
                let _ = *a.get_count(); // Tracked Floem read: subscribes.
                runs.set(runs.get() + 1);
            }
        });
        assert_eq!(runs.get(), 1);

        // Internal read only: the Floem effect must not subscribe to `b`.
        b.change_count(|count| *count += 1);
        assert_eq!(runs.get(), 1);

        a.change_count(|count| *count += 1);
        assert_eq!(runs.get(), 2);
    }

    #[test]
    fn writer_effect_terminates_without_loop() {
        let _harness = Harness::new();
        let mut source = counter::Reactive::new(Counter { count: 0 });
        let target = counter::Reactive::new(Counter { count: 0 });

        let writer_runs = Rc::new(Cell::new(0usize));
        Effect::new({
            let (source, target, writer_runs) =
                (source.clone(), target.clone(), writer_runs.clone());
            move |_| {
                let value = *source.get_count();
                writer_runs.set(writer_runs.get() + 1);
                // Writing rsconnect state from a Floem effect: `Effect::new`
                // takes a plain `Fn`, so clone the captured handle into a
                // local binding the closure owns. The mirror write must not
                // re-trigger this effect, which never reads `target`.
                let mut target = target.clone();
                target.change_count(|count| *count = value + 1);
            }
        });

        let seen = Rc::new(RefCell::new(Vec::new()));
        Effect::new({
            let (target, log) = (target.clone(), seen.clone());
            move |_| log.borrow_mut().push(*target.get_count())
        });

        source.change_count(|count| *count = 5);

        // The writer ran exactly twice (initial + one re-run), and the reader
        // saw the final value. A subscription leak would loop forever here.
        assert_eq!(writer_runs.get(), 2);
        assert_eq!(*seen.borrow(), vec![1, 6]);
    }

    #[test]
    fn dispose_inside_action_is_safe() {
        let _harness = Harness::new();
        let mut counter = counter::Reactive::new(Counter { count: 0 });
        let mut pair = pair::Reactive::new(Pair { a: 0, b: 0 });
        // One mirror per field signal: 1 (counter) + 2 (pair).
        assert_eq!(mirror_count(), 3);

        let seen = Rc::new(RefCell::new(Vec::new()));
        Effect::new({
            let pair = pair.clone();
            let log = seen.clone();
            move |_| log.borrow_mut().push(*pair.get_b())
        });

        rsconnect::run_action(move || {
            // counter's mirror effect waits behind the action's end...
            counter.change_count(|count| *count = 5);
            // ...and disposal mid-action removes it before it ever runs: no
            // write to a dead signal, and Floem disposes the mirror's
            // subscribers with it.
            drop(counter);
            pair.change_b(|b| *b = 9);
        });

        // The dead mirror is gone; the surviving write delivered once, with
        // the final state.
        assert_eq!(mirror_count(), 2);
        assert_eq!(*seen.borrow(), vec![0, 9]);
    }

    #[test]
    fn remove_remote_tears_down_mirrors_and_readd_works() {
        rsconnect::add_remote(FLOEM_REMOTE);
        let mut counter = counter::Reactive::new(Counter { count: 0 });
        assert_eq!(mirror_count(), 1);

        let seen = Rc::new(RefCell::new(Vec::new()));
        Effect::new({
            let counter = counter.clone();
            let log = seen.clone();
            move |_| log.borrow_mut().push(*counter.get_count())
        });
        counter.change_count(|count| *count = 1);
        assert_eq!(*seen.borrow(), vec![0, 1]);

        // Teardown: every mirror goes, and writes after removal are silent.
        rsconnect::remove_remote(FLOEM_REMOTE);
        assert_eq!(mirror_count(), 0);
        counter.change_count(|count| *count = 2);
        assert_eq!(*seen.borrow(), vec![0, 1]);

        // Re-adding the remote mirrors new state again.
        rsconnect::add_remote(FLOEM_REMOTE);
        let mut other = counter::Reactive::new(Counter { count: 10 });
        let other_seen = Rc::new(RefCell::new(Vec::new()));
        Effect::new({
            let other = other.clone();
            let log = other_seen.clone();
            move |_| log.borrow_mut().push(*other.get_count())
        });
        other.change_count(|count| *count = 11);
        assert_eq!(*other_seen.borrow(), vec![10, 11]);

        rsconnect::remove_remote(FLOEM_REMOTE);
    }

    #[test]
    fn create_signal_hook_is_idempotent() {
        let _harness = Harness::new();
        // Raw signal: the hook takes a node key, and macro handles do not
        // expose one.
        let (sig, sig_scope) = rsconnect::scope_with(|| rsconnect::signal(0));
        let key = sig.key();
        assert_eq!(mirror_count(), 1);

        // Running the creation hook twice for one node must not double it.
        super::create_signal(key);
        assert_eq!(mirror_count(), 1);

        // Dropping a bare signal handle does not dispose its node; the owning
        // scope's disposal runs the removal hook.
        sig_scope.dispose();
        assert_eq!(mirror_count(), 0);
    }

    #[test]
    fn computed_change_notifies_subscriber() {
        let _harness = Harness::new();
        let mut boxed = boxed::Reactive::new(Boxed { width: 2 });
        // The field signal and its derived memo are both mirrored.
        assert_eq!(mirror_count(), 2);

        let seen = Rc::new(RefCell::new(Vec::new()));
        Effect::new({
            let boxed = boxed.clone();
            let log = seen.clone();
            move |_| log.borrow_mut().push(*boxed.get_area())
        });
        assert_eq!(*seen.borrow(), vec![4]);

        boxed.change_width(|width| *width = 5);
        assert_eq!(*seen.borrow(), vec![4, 10]);
    }

    #[test]
    fn thread_exit_with_floem_owned_handle_is_clean() {
        // Regression: a `#[reactive]` handle owned by the Floem runtime's
        // thread-local drops during TLS teardown, after rsconnect's disposal
        // state may already be destroyed. The thread must exit without
        // panicking; before the `dispose_node` try_with fix this aborted the
        // whole process.
        let handle = std::thread::spawn(|| {
            rsconnect::add_remote(FLOEM_REMOTE);
            let mut counter = counter::Reactive::new(Counter { count: 0 });
            Effect::new({
                let counter = counter.clone();
                move |_| {
                    let _ = *counter.get_count();
                }
            });
            counter.change_count(|count| *count += 1);
            // No cleanup on purpose: the remote, mirrors and effect all die
            // with the thread.
        });
        handle.join().expect("thread exited during TLS teardown");
    }

    #[test]
    fn graph_returns_to_baseline_after_teardown() {
        let _harness = Harness::new();
        let baseline = rsconnect::count();

        let counter = counter::Reactive::new(Counter { count: 0 });
        let boxed = boxed::Reactive::new(Boxed { width: 1 });
        // Every mirrored node adds its mirror effect's own nodes to the graph.
        assert!(rsconnect::count().0 > baseline.0);

        drop(counter);
        drop(boxed);
        rsconnect::remove_remote(FLOEM_REMOTE);

        // Disposal and remote teardown leave the graph exactly as it was.
        assert_eq!(rsconnect::count(), baseline);
    }

    /// A silent set applies the value without notifying: the mirror effect
    /// must not run, so subscribers must not re-run — and the next notifying
    /// write must still deliver, seeing the silently-set value. Raw signal:
    /// the macro handles have no silent setter.
    #[test]
    fn silent_set_does_not_notify_mirror() {
        let _harness = Harness::new();
        let (sig, sig_scope) = rsconnect::scope_with(|| rsconnect::signal(0));

        let seen = Rc::new(RefCell::new(Vec::new()));
        Effect::new({
            let log = seen.clone();
            move |_| {
                log.borrow_mut().push(sig.get());
            }
        });
        assert_eq!(*seen.borrow(), vec![0]);

        sig.set_silent(99);
        assert_eq!(sig.get(), 99, "the value itself must be applied");
        assert_eq!(
            *seen.borrow(),
            vec![0],
            "a silent set must not notify mirror subscribers"
        );

        sig.set(100);
        assert_eq!(
            *seen.borrow(),
            vec![0, 100],
            "the next notifying write must still flush"
        );

        sig_scope.dispose();
    }

    /// Untracked reads (`get_untracked`, `peek`) must never subscribe the
    /// surrounding Floem context, while a tracked read in the same effect
    /// still does. Raw signals: this pins the untracked-read contract at the
    /// hook level, where the macro accessors cannot reach.
    #[test]
    fn untracked_reads_never_subscribe() {
        let _harness = Harness::new();
        let (untracked, untracked_scope) = rsconnect::scope_with(|| rsconnect::signal(0));
        let (tracked, tracked_scope) = rsconnect::scope_with(|| rsconnect::signal(10));

        let seen = Rc::new(RefCell::new(Vec::new()));
        Effect::new({
            let log = seen.clone();
            move |_| {
                log.borrow_mut().push((
                    untracked.get_untracked(),
                    *untracked.peek(),
                    tracked.get(),
                ));
            }
        });
        assert_eq!(*seen.borrow(), vec![(0, 0, 10)]);

        // Changes to the untracked signal alone must not re-run the effect.
        untracked.set(5);
        untracked.set(6);
        assert_eq!(
            *seen.borrow(),
            vec![(0, 0, 10)],
            "untracked reads must not subscribe"
        );

        // The tracked read in the same effect still subscribes, and the
        // re-run observes the latest untracked values.
        tracked.set(11);
        assert_eq!(*seen.borrow(), vec![(0, 0, 10), (6, 6, 11)]);

        untracked_scope.dispose();
        tracked_scope.dispose();
    }

    /// Batching defers notifications, not subscriptions: a tracked read made
    /// inside a `run_action` body subscribes the surrounding Floem effect.
    #[test]
    fn reads_inside_run_action_still_subscribe() {
        let _harness = Harness::new();
        let mut counter = counter::Reactive::new(Counter { count: 0 });

        let seen = Rc::new(RefCell::new(Vec::new()));
        Effect::new({
            let counter = counter.clone();
            let log = seen.clone();
            move |_| {
                rsconnect::run_action(|| {
                    log.borrow_mut().push(*counter.get_count());
                });
            }
        });
        assert_eq!(*seen.borrow(), vec![0]);

        counter.change_count(|count| *count = 1);
        assert_eq!(
            *seen.borrow(),
            vec![0, 1],
            "reads inside run_action must still subscribe"
        );
    }

    /// A computed getter is user code: it can create and dispose nodes while
    /// the creation and read hooks run. The mirror map and its borrows must
    /// survive that re-entrancy, and the computed must keep mirroring.
    #[test]
    fn computed_getter_can_create_and_dispose_nodes() {
        let _harness = Harness::new();

        let mut probe = probe::Reactive::new(Probe { seed: 1 });

        let seen = Rc::new(RefCell::new(Vec::new()));
        Effect::new({
            let probe = probe.clone();
            let log = seen.clone();
            move |_| log.borrow_mut().push(*probe.get_doubled())
        });
        assert_eq!(*seen.borrow(), vec![2]);

        // The getter ran inside propagation and inside the tracked read; the
        // temporary nodes left no trace behind.
        let settled = rsconnect::count();

        probe.change_seed(|seed| *seed = 5);
        assert_eq!(*seen.borrow(), vec![2, 10], "the computed keeps mirroring");
        // The getter ran again for the new value; still no trace.
        assert_eq!(rsconnect::count(), settled, "temporary nodes left no trace");
    }

    thread_local! {
        /// Mock remote state: created keys and read count, for the chaining
        /// test below.
        static MOCK: RefCell<(Vec<NodeKey>, usize)> = const { RefCell::new((Vec::new(), 0)) };
        /// How many times the mock's `run_action` hook ran: proof the hook
        /// chain reached it through the Floem remote's layer.
        static MOCK_ACTIONS: Cell<usize> = const { Cell::new(0) };
    }

    fn mock_create(key: NodeKey) {
        MOCK.with(|mock| mock.borrow_mut().0.push(key));
    }

    fn mock_read(_key: NodeKey) {
        MOCK.with(|mock| mock.borrow_mut().1 += 1);
    }

    fn mock_remove(key: NodeKey) {
        MOCK.with(|mock| mock.borrow_mut().0.retain(|k| *k != key));
    }

    fn mock_untrack(f: &dyn Fn()) {
        f();
    }

    fn mock_run_action(f: &dyn Fn()) {
        MOCK_ACTIONS.with(|actions| actions.set(actions.get() + 1));
        f();
    }

    fn mock_cleanup() {
        MOCK.with(|mock| mock.borrow_mut().0.clear());
    }

    const MOCK_REMOTE: rsconnect::Remote = rsconnect::Remote {
        create_signal: mock_create,
        read_signal: mock_read,
        remove_signal: mock_remove,
        untrack: mock_untrack,
        run_action: mock_run_action,
        on_remote_cleanup: mock_cleanup,
    };

    /// Two remotes at once: every hook fans out to both, `untrack` and
    /// `run_action` chain through both, and removing one remote leaves the
    /// other's mirrors and subscriptions untouched.
    #[test]
    fn multiple_remotes_chain_and_teardown_independently() {
        let _harness = Harness::new();
        rsconnect::add_remote(MOCK_REMOTE);

        let mut counter = counter::Reactive::new(Counter { count: 0 });
        assert!(
            !MOCK.with(|mock| mock.borrow().0.is_empty()),
            "the mock saw the creation"
        );

        let seen = Rc::new(RefCell::new(Vec::new()));
        Effect::new({
            let counter = counter.clone();
            let log = seen.clone();
            move |_| log.borrow_mut().push(*counter.get_count())
        });
        let reads_after_subscribe = MOCK.with(|mock| mock.borrow().1);
        assert!(reads_after_subscribe > 0, "the mock saw forwarded reads");

        // Both remotes chain through one action: the Floem side flushes once
        // with the final state, the mock side sees the body run.
        rsconnect::run_action(|| {
            counter.change_count(|count| *count = 1);
            counter.change_count(|count| *count = 2);
        });
        assert_eq!(*seen.borrow(), vec![0, 2]);
        assert!(
            MOCK_ACTIONS.with(|actions| actions.get()) > 0,
            "the mock's run_action hook ran inside the chain"
        );

        // Removing the mock remote tears nothing on the Floem side.
        rsconnect::remove_remote(MOCK_REMOTE);
        assert_eq!(
            MOCK.with(|mock| mock.borrow().0.len()),
            0,
            "mock cleanup ran"
        );
        counter.change_count(|count| *count = 3);
        assert_eq!(
            *seen.borrow(),
            vec![0, 2, 3],
            "the Floem mirror survived the mock's removal"
        );
    }

    /// A scheduler that queues closures and runs them only when drained, so a
    /// test controls exactly when the remote's updates run.
    /// Cloneable: the registration and the test share one queue.
    type Queue = Rc<RefCell<Vec<Box<dyn Fn()>>>>;

    #[derive(Clone)]
    struct QueueScheduler(Queue);

    impl rsconnect::RemoteScheduler for QueueScheduler {
        fn schedule(&self, fun: Box<dyn Fn()>) {
            self.0.borrow_mut().push(fun);
        }
    }

    impl QueueScheduler {
        fn drain(&self) {
            let queued = std::mem::take(&mut *self.0.borrow_mut());
            for fun in queued {
                fun();
            }
        }

        fn len(&self) -> usize {
            self.0.borrow().len()
        }
    }

    /// With a scheduler configured, every write to a remote signal goes to it
    /// instead of being applied: subscribers see nothing until the queue
    /// drains. The scheduler chooses when and how updates run; draining
    /// inside one Floem batch here is one valid choice, and remote signals
    /// carry change only, so any strategy converges on the final state.
    #[test]
    fn scheduler_defers_remote_signal_writes_until_drained() {
        let scheduler = QueueScheduler(Rc::new(RefCell::new(Vec::new())));
        let _harness = Harness::with_options(rsconnect::RemoteOptions {
            scheduler: Some(Box::new(scheduler.clone())),
        });

        let mut counter = counter::Reactive::new(Counter { count: 0 });
        // The remote signal's creation-time first pass schedules an update
        // too; drain it so the assertions below count only the writes under
        // test. Nobody has subscribed yet, so that update changes nothing.
        Effect::batch(|| scheduler.drain());

        let seen = Rc::new(RefCell::new(Vec::new()));
        Effect::new({
            let counter = counter.clone();
            let log = seen.clone();
            move |_| log.borrow_mut().push(*counter.get_count())
        });
        assert_eq!(*seen.borrow(), vec![0]);

        counter.change_count(|count| *count = 1);
        counter.change_count(|count| *count = 2);
        assert_eq!(scheduler.len(), 2, "each write is handed to the scheduler");
        assert_eq!(
            *seen.borrow(),
            vec![0],
            "subscribers see nothing before the queue drains"
        );

        Effect::batch(|| scheduler.drain());
        assert_eq!(
            *seen.borrow(),
            vec![0, 2],
            "the drained writes re-run the effect with the final value"
        );
    }

    /// Writes made inside `run_action` reach the scheduler too: each changed
    /// node's mirror write is handed to it when the action ends, and the drain
    /// re-runs subscribers once with the final state.
    #[test]
    fn scheduler_receives_action_flush_at_end() {
        let scheduler = QueueScheduler(Rc::new(RefCell::new(Vec::new())));
        let _harness = Harness::with_options(rsconnect::RemoteOptions {
            scheduler: Some(Box::new(scheduler.clone())),
        });

        let mut pair = pair::Reactive::new(Pair { a: 0, b: 0 });
        // Drain the two creation-time updates first: the assertions below
        // count only the writes under test.
        Effect::batch(|| scheduler.drain());

        let seen = Rc::new(RefCell::new(Vec::new()));
        Effect::new({
            let pair = pair.clone();
            let log = seen.clone();
            move |_| log.borrow_mut().push((*pair.get_a(), *pair.get_b()))
        });
        assert_eq!(*seen.borrow(), vec![(0, 0)]);

        rsconnect::run_action(|| {
            pair.change_a(|a| *a = 1);
            pair.change_a(|a| *a = 2);
            pair.change_b(|b| *b = 3);
        });
        assert_eq!(
            scheduler.len(),
            2,
            "each changed node's write reached the scheduler when the action ended"
        );
        assert_eq!(
            *seen.borrow(),
            vec![(0, 0)],
            "subscribers see nothing before the queue drains"
        );

        Effect::batch(|| scheduler.drain());
        assert_eq!(
            *seen.borrow(),
            vec![(0, 0), (2, 3)],
            "the drained flush re-runs the effect once with the final state"
        );
    }

    /// Draining outside a batch lets every queued write run its effects on
    /// its own: a signal updated several times re-runs the same effect once
    /// per write, and every run reads the final state.
    #[test]
    fn scheduler_unbatched_drain_reruns_effect_per_write() {
        let scheduler = QueueScheduler(Rc::new(RefCell::new(Vec::new())));
        let _harness = Harness::with_options(rsconnect::RemoteOptions {
            scheduler: Some(Box::new(scheduler.clone())),
        });

        let mut counter = counter::Reactive::new(Counter { count: 0 });
        // Drain the creation-time update so the log below counts only the
        // writes under test.
        Effect::batch(|| scheduler.drain());

        let seen = Rc::new(RefCell::new(Vec::new()));
        Effect::new({
            let counter = counter.clone();
            let log = seen.clone();
            move |_| log.borrow_mut().push(*counter.get_count())
        });
        assert_eq!(*seen.borrow(), vec![0]);

        // Three updates to one signal, all queued before any of them runs.
        counter.change_count(|count| *count = 1);
        counter.change_count(|count| *count = 2);
        counter.change_count(|count| *count = 3);
        assert_eq!(scheduler.len(), 3, "each update queued one write");

        // No batch around the drain: each write runs effects immediately.
        scheduler.drain();
        assert_eq!(
            *seen.borrow(),
            vec![0, 3, 3, 3],
            "every queued write re-ran the effect; all three reads saw the final value"
        );
    }

    /// Wrapping the drain in `run_action` batches the writes: a signal
    /// updated several times re-runs each effect once with the final state.
    #[test]
    fn scheduler_run_action_wrapped_drain_reruns_effect_once() {
        let scheduler = QueueScheduler(Rc::new(RefCell::new(Vec::new())));
        let _harness = Harness::with_options(rsconnect::RemoteOptions {
            scheduler: Some(Box::new(scheduler.clone())),
        });

        let mut counter = counter::Reactive::new(Counter { count: 0 });
        Effect::batch(|| scheduler.drain());

        let seen = Rc::new(RefCell::new(Vec::new()));
        Effect::new({
            let counter = counter.clone();
            let log = seen.clone();
            move |_| log.borrow_mut().push(*counter.get_count())
        });
        assert_eq!(*seen.borrow(), vec![0]);

        counter.change_count(|count| *count = 1);
        counter.change_count(|count| *count = 2);
        counter.change_count(|count| *count = 3);
        assert_eq!(scheduler.len(), 3, "each update queued one write");

        rsconnect::run_action(|| scheduler.drain());
        assert_eq!(
            *seen.borrow(),
            vec![0, 3],
            "the batched writes re-ran the effect once with the final value"
        );
    }
}
