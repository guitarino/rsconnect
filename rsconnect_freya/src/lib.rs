//! # rsconnect_freya
//!
//! Freya bindings for [`rsconnect`](https://github.com/guitarino/rsconnect/tree/main/README.md)'s signals-based reactive state. Register
//! [`FREYA_REMOTE`] with [`rsconnect::add_remote`] before you create any
//! state, on every thread that uses reactive state. Every signal, computed, or
//! `#[reactive]` struct read inside a Freya component render, effect, or task
//! subscribes that context to the value. When the value changes, the component
//! re-renders or the effect re-runs. You never have to write a notify call or
//! manage a subscription by hand. Reads and writes stay ordinary rsconnect
//! calls.
//!
//! ```rust,no_run
//! use freya::prelude::*;
//! use rsconnect_freya::FREYA_REMOTE;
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
//! /// The window's view: freya renders this component per window. Tracked
//! /// reads subscribe it to both values; the button writes through rsconnect.
//! fn counter_view(counter: counter::Reactive) -> impl IntoElement {
//!     let count = *counter.get_count();
//!     let doubled = *counter.get_doubled();
//!
//!     rect()
//!         .padding(24.0)
//!         .child(label().text(format!("Count: {count}")))
//!         .child(label().text(format!("Doubled: {doubled}")))
//!         .child(
//!             Button::new()
//!                 .on_press({
//!                     let mut counter = counter.clone();
//!                     move |_| {
//!                         counter.change_count(|count| *count += 1);
//!                     }
//!                 })
//!                 .child("Increment"),
//!         )
//! }
//!
//! # fn main() {
//!     rsconnect::add_remote(FREYA_REMOTE);
//!     let counter = counter::Reactive::new(Counter { count: 0 });
//!     // Type-check the view without opening a window. Your app hands it to
//!     // launch through WindowConfig, as the crate README shows.
//!     let _view = counter_view(counter);
//! # }
//! ```
//!
//! The window reads `count` and its derived value `doubled`. Clicking Increment
//! writes `count` through rsconnect. The binding then updates each node's
//! mirrored remote signal, a unit-payload Freya [`State`] standing in for the
//! node, and Freya re-renders the window once with the new values. Component
//! renders re-render. Global and component effects re-run on the next task
//! poll, and repeated notifications between polls coalesce into a single
//! re-run. `rsconnect::run_action` defers writes to mirrored remote signals
//! until the outermost action completes, so subscribers flush once with the
//! final state.
//!
//! Tracked reads forward through the remote, so they subscribe. Untracked
//! reads (`peek`, `get_untracked`, and reads inside [`rsconnect::untrack`])
//! opt out.
//!
//! You can own [`ReactiveSetup`](rsconnect::ReactiveSetup) state in a component
//! with [`use_reactive_provider`] and read it in descendants with
//! [`use_reactive_state`]: the hook runs your factory once per component
//! instance, Freya provides the state through context, and unmounting the
//! component disposes its scope, which tears the state's graph down.
//!
//! See the [crate README](https://github.com/guitarino/rsconnect/tree/main/rsconnect_freya/README.md)
//! for installation and the subscription details.

mod setup;

pub use setup::{use_reactive_provider, use_reactive_state};

use std::{
    cell::{Cell, RefCell},
    collections::{HashMap, HashSet},
    panic::{AssertUnwindSafe, catch_unwind, resume_unwind},
};

use freya::prelude::{ReactiveContext, State};
use generational_box::{AnyStorage, UnsyncStorage};
use rsconnect::{NodeKey, Scope, with_remote_options};

thread_local! {
    /// Mirrored Freya state plus the rsconnect scope owning its mirror effect,
    /// per rsconnect node key.
    static SIGNAL_MAP: RefCell<HashMap<NodeKey, (State<()>, Scope)>> =
        RefCell::new(HashMap::new());

    /// Depth of active `untrack` hooks. Tracked reads forward as subscriptions
    /// only while this is zero.
    static UNTRACK_DEPTH: Cell<usize> = const { Cell::new(0) };

    /// Depth of active `run_action` hooks. Mirror writes are collected into
    /// [`PENDING_WRITES`] instead of applied while this is nonzero.
    static BATCH_DEPTH: Cell<usize> = const { Cell::new(0) };

    /// Nodes whose mirror write is deferred until the outermost action ends.
    static PENDING_WRITES: RefCell<HashSet<NodeKey>> = RefCell::new(HashSet::new());
}

/// Write a mirror. Freya notifies subscribers on every write regardless of the
/// value, so the unit payload carries change only. A failed write means the
/// mirror was torn down underneath us (thread-exit teardown), which is safe to
/// skip.
fn write_mirror(state: State<()>) {
    if let Some(mut value) = state.try_write_unchecked() {
        *value = ();
    }
}

/// Write one node's remote signal: through the registration's scheduler when
/// one is configured, immediately otherwise. Plain writes and the
/// end-of-action flush both go through here, so a configured scheduler runs
/// every update exactly once.
fn write_remote_signal(state: State<()>) {
    let scheduled = with_remote_options(&FREYA_REMOTE, |options| {
        if let Some(scheduler) = options.and_then(|options| options.scheduler.as_ref()) {
            scheduler.schedule(Box::new(move || write_mirror(state)));
            true
        } else {
            false
        }
    });
    if !scheduled {
        write_mirror(state);
    }
}

fn create_signal(key: NodeKey) {
    // try_with: remote hooks must survive thread-local destruction ordering at
    // thread exit (the mirror map may already be gone).
    let already = SIGNAL_MAP.try_with(|map| map.borrow().contains_key(&key));
    if already.unwrap_or(false) {
        return;
    }
    // The mirror is a unit-payload State: Freya notifies on every write, and
    // the value readers need comes from rsconnect itself. create_global needs
    // no Freya scope, so mirrors work inside components, in global tasks, and
    // headless.
    let state = State::create_global(());
    // Build outside any map borrow: the mirror effect runs immediately below
    // and can re-enter these hooks (a computed getter reads other nodes).
    let scope = rsconnect::scope(move || {
        rsconnect::effect(move || {
            // Track the original node: the mirror re-runs when it changes.
            rsconnect::read_signal_by_key(key);
            // Freya writes notify subscribers through no rsconnect tracking,
            // so no untrack wrapper is needed around the write itself.
            if BATCH_DEPTH.with(|depth| depth.get()) > 0 {
                PENDING_WRITES.with(|pending| {
                    pending.borrow_mut().insert(key);
                });
            } else {
                write_remote_signal(state);
            }
        });
    });
    let _ = SIGNAL_MAP.try_with(|map| {
        map.borrow_mut().entry(key).or_insert((state, scope));
    });
}

fn read_signal(key: NodeKey) {
    // Reads performed by rsconnect-internal effects (mirror effects, computed
    // getters, flush cascades) must not subscribe the surrounding Freya
    // context: the read belongs to the rsconnect effect, not to whatever Freya
    // component or task is lexically on the stack. Leaking that subscription
    // makes Freya effects re-run on internal reads, which loops forever when
    // their body writes again. Legitimate Freya reads (component renders,
    // effect bodies, including inside `run_action` closures, where no rsconnect
    // effect is executing) have no rsconnect effect current and still forward.
    if rsconnect::current_effect().is_some() {
        return;
    }
    // Untracked reads opt out of the coupling, matching `untrack` on this side.
    if UNTRACK_DEPTH.with(|depth| depth.get()) > 0 {
        return;
    }
    let _ = SIGNAL_MAP.try_with(|map| {
        if let Some((state, _)) = map.borrow().get(&key) {
            // Subscribes the current Freya context (if any) to the mirror. The
            // value itself is read from rsconnect by the caller, so the
            // mirror's payload is discarded.
            let _ = state.try_read();
        }
    });
}

fn remove_signal(key: NodeKey) {
    PENDING_WRITES.with(|pending| {
        pending.borrow_mut().remove(&key);
    });
    // Take the entry out before disposing: disposal re-enters these hooks.
    let scope = SIGNAL_MAP
        .try_with(|map| map.borrow_mut().remove(&key).map(|(_state, scope)| scope))
        .ok()
        .flatten();
    if let Some(scope) = scope {
        scope.dispose();
    }
}

fn on_remote_cleanup() {
    PENDING_WRITES.with(|pending| pending.borrow_mut().clear());
    // Collect scopes first and dispose outside the borrow: disposal re-enters
    // the map, and rsconnect won't call back into this remote after removal.
    let scopes: Vec<Scope> = SIGNAL_MAP
        .try_with(|map| {
            let mut map = map.borrow_mut();
            let scopes = map.values().map(|(_state, scope)| *scope).collect();
            map.clear();
            scopes
        })
        .unwrap_or_default();
    for scope in scopes {
        scope.dispose();
    }
}

/// Apply every mirror write deferred by `run_action` once, with the final
/// rsconnect state, so subscribers flush exactly once per action.
fn flush_pending() {
    let keys: Vec<NodeKey> = PENDING_WRITES.with(|pending| pending.borrow_mut().drain().collect());
    for key in keys {
        // The mirror may have been disposed mid-action; skip missing entries.
        if let Ok(Some((state, _))) = SIGNAL_MAP.try_with(|map| map.borrow().get(&key).copied()) {
            write_remote_signal(state);
        }
    }
}

fn untrack(f: &dyn Fn()) {
    UNTRACK_DEPTH.with(|depth| depth.set(depth.get() + 1));

    // Freya has no "suspend tracking" switch, so the body runs with a
    // throwaway reactive context on top of the stack instead: any Freya read
    // inside subscribes it rather than the caller's real context, and it is
    // dropped with its subscriptions afterwards. The owner must outlive the
    // context, so both live to the end of this hook.
    let owner = UnsyncStorage::owner();
    let (_notification, throwaway) = ReactiveContext::new_for_async(&owner);

    // A panic inside the body is caught here and re-raised after the stack is
    // restored: `ReactiveContext::run` pops only on normal return, so letting a
    // panic escape would strand the throwaway context on the stack. This
    // matches samara's own Drop-guard-based untrack.
    let outcome = RefCell::new(None);
    let throwaway_for_run = throwaway.clone();
    ReactiveContext::run(throwaway_for_run, || {
        *outcome.borrow_mut() = Some(catch_unwind(AssertUnwindSafe(f)));
    });
    throwaway.clear_subscriptions();

    UNTRACK_DEPTH.with(|depth| depth.set(depth.get() - 1));
    if let Some(Err(payload)) = outcome.into_inner() {
        resume_unwind(payload);
    }
}

fn run_action(f: &dyn Fn()) {
    let depth = BATCH_DEPTH.with(|depth| {
        let next = depth.get() + 1;
        depth.set(next);
        next
    });

    // As in `untrack`, a panic must not strand the batching depth (which would
    // defer every later mirror write forever) or drop pending notifications:
    // catch, restore the depth, flush whatever changed, then re-raise.
    let outcome = RefCell::new(None);
    *outcome.borrow_mut() = Some(catch_unwind(AssertUnwindSafe(f)));
    BATCH_DEPTH.with(|depth| depth.set(depth.get() - 1));
    if depth == 1 {
        flush_pending();
    }
    if let Some(Err(payload)) = outcome.into_inner() {
        resume_unwind(payload);
    }
}

/// The Freya remote: gives every rsconnect signal and computed a mirrored
/// remote signal, a Freya `State<()>` standing in for the node. It chains
/// `untrack` and `run_action` through Freya's tracking and task notifications.
/// Register it with [`rsconnect::add_remote`] before you create state.
/// [`rsconnect::remove_remote`] tears down the mirrored remote signals created
/// while it was registered. Registering with [`rsconnect::add_remote_with_options`]
/// and a [`rsconnect::RemoteScheduler`] instead lets you decide when the
/// remote's effects run.
pub const FREYA_REMOTE: rsconnect::Remote = rsconnect::Remote {
    create_signal,
    read_signal,
    remove_signal,
    untrack,
    run_action,
    on_remote_cleanup,
};

#[cfg(test)]
mod tests {
    //! Adversarial unit tests for the hook logic above. Freya's UI is not
    //! involved: every observer is a headless global Freya effect driven by a
    //! manually polled task pool, and the tests additionally probe the
    //! thread-local hook state directly (batch/untrack depth, pending-write
    //! set, mirror map) to pin down invariants the public behavior alone
    //! cannot distinguish.
    //!
    //! Each test runs on its own libtest thread, so the thread-local remote
    //! registry, mirror map, and Freya global contexts are isolated per test.

    use std::{
        cell::RefCell,
        panic::{AssertUnwindSafe, catch_unwind},
        rc::Rc,
    };

    use freya::prelude::{Effect, GlobalContexts, GlobalTasks};
    use futures_util::task::noop_waker;

    use super::*;

    /// Headless harness: registers `FREYA_REMOTE` and a global task pool on
    /// the current thread and tears both down on drop, so consecutive tests
    /// start from clean rsconnect/Freya thread-local state.
    struct Headless {
        globals: GlobalContexts,
        tasks: GlobalTasks,
    }

    impl Headless {
        fn new() -> Self {
            Self::with_options(rsconnect::RemoteOptions::default())
        }

        fn with_options(options: rsconnect::RemoteOptions) -> Self {
            rsconnect::add_remote_with_options(FREYA_REMOTE, options);
            let globals = GlobalContexts::register();
            let tasks = globals.insert_context(GlobalTasks::new(noop_waker()));
            Self { globals, tasks }
        }

        /// Poll the task graph a few rounds: enough for an effect's first
        /// pass and for one round of notification-driven re-runs. Extra
        /// polls without pending notifications cannot produce extra re-runs,
        /// so exact-count assertions stay deterministic.
        fn settle(&self) {
            for _ in 0..3 {
                self.tasks.poll();
            }
        }

        fn spawn_effect(&self, callback: impl FnMut() + 'static) {
            Effect::create_global(callback);
        }
    }

    impl Drop for Headless {
        fn drop(&mut self) {
            self.tasks.clear();
            rsconnect::remove_remote(FREYA_REMOTE);
            self.globals.unregister();
        }
    }

    // White-box probes into the hook state.

    fn batch_depth() -> usize {
        BATCH_DEPTH.with(|d| d.get())
    }

    fn untrack_depth() -> usize {
        UNTRACK_DEPTH.with(|d| d.get())
    }

    fn is_pending(key: NodeKey) -> bool {
        PENDING_WRITES.with(|p| p.borrow().contains(&key))
    }

    fn pending_len() -> usize {
        PENDING_WRITES.with(|p| p.borrow().len())
    }

    fn is_mirrored(key: NodeKey) -> bool {
        SIGNAL_MAP
            .try_with(|m| m.borrow().contains_key(&key))
            .unwrap_or(false)
    }

    fn mirror_count() -> usize {
        SIGNAL_MAP
            .try_with(|m| m.borrow().len())
            .unwrap_or(usize::MAX)
    }

    /// Baseline propagation plus burst coalescing: a Freya effect that
    /// tracked-read an rsconnect signal re-runs on change, and repeated
    /// writes between polls deliver exactly one re-run with the final value.
    #[test]
    fn change_notifies_subscriber_and_bursts_coalesce() {
        let harness = Headless::new();
        let sig = rsconnect::signal(0);
        let seen = Rc::new(RefCell::new(Vec::new()));
        let seen2 = Rc::clone(&seen);
        harness.spawn_effect(move || seen2.borrow_mut().push(sig.get()));

        harness.settle();
        assert_eq!(*seen.borrow(), vec![0], "effect's first pass runs");

        sig.set(1);
        harness.settle();
        assert_eq!(*seen.borrow(), vec![0, 1]);

        // A burst between polls must coalesce into a single re-run carrying
        // the final value, not one re-run per write.
        sig.set(2);
        sig.set(3);
        sig.set(4);
        harness.settle();
        assert_eq!(
            *seen.borrow(),
            vec![0, 1, 4],
            "burst of writes must coalesce into one delivery of the final value"
        );

        // Hook state must be clean outside any action.
        assert_eq!(batch_depth(), 0);
        assert_eq!(pending_len(), 0);
    }

    /// `set_silent` applies the value without notifying: the mirror effect
    /// must not run, so subscribers must not re-run, but the next notifying
    /// write must still deliver (and see the silently-set value).
    #[test]
    fn silent_set_does_not_notify_mirror() {
        let harness = Headless::new();
        let sig = rsconnect::signal(0);
        let seen = Rc::new(RefCell::new(Vec::new()));
        let seen2 = Rc::clone(&seen);
        harness.spawn_effect(move || seen2.borrow_mut().push(sig.get()));

        harness.settle();
        assert_eq!(*seen.borrow(), vec![0]);

        sig.set_silent(99);
        assert_eq!(sig.get(), 99, "the value itself must be applied");
        harness.settle();
        assert_eq!(
            *seen.borrow(),
            vec![0],
            "a silent set must not notify mirror subscribers"
        );

        sig.set(100);
        harness.settle();
        assert_eq!(
            *seen.borrow(),
            vec![0, 100],
            "the next notifying write must still flush"
        );
    }

    /// Untracked reads (`get_untracked`, `peek`) must never subscribe the
    /// surrounding Freya context, while tracked reads in the same effect
    /// still do.
    #[test]
    fn untracked_reads_never_subscribe() {
        let harness = Headless::new();
        let untracked = rsconnect::signal(0);
        let tracked = rsconnect::signal(10);
        let seen = Rc::new(RefCell::new(Vec::new()));
        let seen2 = Rc::clone(&seen);
        harness.spawn_effect(move || {
            seen2
                .borrow_mut()
                .push((untracked.get_untracked(), *untracked.peek(), tracked.get()))
        });

        harness.settle();
        assert_eq!(*seen.borrow(), vec![(0, 0, 10)]);

        // Changes to the untracked signal alone must not re-run the effect.
        untracked.set(5);
        untracked.set(6);
        harness.settle();
        assert_eq!(
            *seen.borrow(),
            vec![(0, 0, 10)],
            "untracked reads must not subscribe"
        );

        // The tracked read in the same effect still subscribes, and the
        // re-run observes the latest untracked values.
        tracked.set(11);
        harness.settle();
        assert_eq!(*seen.borrow(), vec![(0, 0, 10), (6, 6, 11)]);
    }

    /// `rsconnect::untrack` must suspend the subscription for reads inside
    /// its body, and tracking must resume for reads after it returns
    /// (UNTRACK_DEPTH restored exactly).
    #[test]
    fn untrack_suspends_and_restores_tracking() {
        let harness = Headless::new();
        let a = rsconnect::signal(0);
        let b = rsconnect::signal(0);
        let c = rsconnect::signal(0);
        let seen = Rc::new(RefCell::new(Vec::new()));
        let seen2 = Rc::clone(&seen);
        harness.spawn_effect(move || {
            let av = a.get();
            rsconnect::untrack(|| {
                // The hook must see itself active while the body runs.
                assert_eq!(untrack_depth(), 1);
                let _ = b.get();
            });
            let cv = c.get();
            seen2.borrow_mut().push((av, cv));
        });

        harness.settle();
        assert_eq!(*seen.borrow(), vec![(0, 0)]);
        assert_eq!(untrack_depth(), 0, "depth must be restored after the hook");

        // The untracked read must not have subscribed.
        b.set(1);
        harness.settle();
        assert_eq!(
            *seen.borrow(),
            vec![(0, 0)],
            "reads inside untrack must not subscribe"
        );

        // Reads after the untrack block still subscribe (depth accounting
        // did not leak into the surrounding context).
        c.set(1);
        harness.settle();
        assert_eq!(*seen.borrow(), vec![(0, 0), (0, 1)]);
        a.set(1);
        harness.settle();
        assert_eq!(*seen.borrow(), vec![(0, 0), (0, 1), (1, 1)]);
    }

    /// Nested `untrack` hooks compose: depth is 1, then 2, then back to 0,
    /// and the inner body runs with tracking suspended exactly once.
    #[test]
    fn nested_untrack_depth_accounting() {
        let harness = Headless::new();
        (FREYA_REMOTE.untrack)(&|| {
            assert_eq!(untrack_depth(), 1);
            (FREYA_REMOTE.untrack)(&|| {
                assert_eq!(untrack_depth(), 2);
            });
            assert_eq!(untrack_depth(), 1, "inner untrack must restore depth");
        });
        assert_eq!(untrack_depth(), 0);
        // Keep the harness meaningful for the thread-local teardown path.
        drop(harness);
    }

    /// `run_action` defers mirror writes and flushes exactly once with the
    /// final state at the outermost action's end.
    #[test]
    fn run_action_flushes_once_with_final_state() {
        let harness = Headless::new();
        let a = rsconnect::signal(0);
        let b = rsconnect::signal(0);
        let seen = Rc::new(RefCell::new(Vec::new()));
        let seen2 = Rc::clone(&seen);
        harness.spawn_effect(move || seen2.borrow_mut().push((a.get(), b.get())));

        harness.settle();
        assert_eq!(*seen.borrow(), vec![(0, 0)]);

        rsconnect::run_action(|| {
            a.set(1);
            a.set(2);
            b.set(3);
        });
        assert_eq!(batch_depth(), 0, "action must restore the batch depth");
        assert_eq!(
            pending_len(),
            0,
            "the action must flush every pending write"
        );

        harness.settle();
        assert_eq!(
            *seen.borrow(),
            vec![(0, 0), (2, 3)],
            "subscribers must flush exactly once with the final state"
        );
    }

    /// Direct-hook white-box: nested `run_action` calls compose the depth,
    /// mirror writes stay deferred until the outermost action ends, and the
    /// flush delivers one notification with the final value.
    #[test]
    fn nested_run_action_defers_until_outermost() {
        let harness = Headless::new();
        let sig = rsconnect::signal(0);
        let seen = Rc::new(RefCell::new(Vec::new()));
        let seen2 = Rc::clone(&seen);
        harness.spawn_effect(move || seen2.borrow_mut().push(sig.get()));
        harness.settle();
        assert_eq!(*seen.borrow(), vec![0]);

        let key = sig.key();
        (FREYA_REMOTE.run_action)(&|| {
            assert_eq!(batch_depth(), 1);
            sig.set(1);
            assert!(is_pending(key), "write inside an action must be deferred");

            (FREYA_REMOTE.run_action)(&|| {
                assert_eq!(batch_depth(), 2, "nested actions must compose depth");
                sig.set(2);
                assert!(is_pending(key), "inner action must not flush early");
            });

            assert_eq!(batch_depth(), 1, "inner action must restore the depth");
            assert!(
                is_pending(key),
                "the inner action's end must not flush: only the outermost may"
            );
            assert_eq!(mirror_count(), 1, "the mirror must still exist mid-action");
        });

        assert_eq!(batch_depth(), 0);
        assert_eq!(
            pending_len(),
            0,
            "the outermost action must flush every deferred write"
        );

        harness.settle();
        assert_eq!(
            *seen.borrow(),
            vec![0, 2],
            "the flush must deliver one notification carrying the final value"
        );
    }

    /// Tracked reads performed inside a `run_action` closure must still
    /// subscribe the surrounding Freya context (batching defers notifications,
    /// not subscriptions).
    #[test]
    fn reads_inside_run_action_still_subscribe() {
        let harness = Headless::new();
        let a = rsconnect::signal(0);
        let seen = Rc::new(RefCell::new(Vec::new()));
        let seen2 = Rc::clone(&seen);
        harness.spawn_effect(move || {
            rsconnect::run_action(|| {
                seen2.borrow_mut().push(a.get());
            });
        });

        harness.settle();
        assert_eq!(*seen.borrow(), vec![0]);

        a.set(1);
        harness.settle();
        assert_eq!(
            *seen.borrow(),
            vec![0, 1],
            "reads inside run_action must still subscribe"
        );
        assert_eq!(batch_depth(), 0);
    }

    /// A write deferred inside `untrack` within a `run_action` is still
    /// batched: the untrack hook must not flush or bypass the action.
    /// Driven through the hooks directly so the mirror effects run
    /// synchronously on each write (under `rsconnect::run_action`, samara
    /// defers dependent effects until the batch ends, so the deferral is
    /// only observable at the end, which `run_action_flushes_once_with_final_state`
    /// covers).
    #[test]
    fn untrack_inside_run_action_still_batches() {
        let harness = Headless::new();
        let a = rsconnect::signal(0);
        let b = rsconnect::signal(0);
        let seen = Rc::new(RefCell::new(Vec::new()));
        let seen2 = Rc::clone(&seen);
        harness.spawn_effect(move || seen2.borrow_mut().push((a.get(), b.get())));
        harness.settle();

        (FREYA_REMOTE.run_action)(&|| {
            rsconnect::untrack(|| {
                a.set(1);
            });
            assert!(
                is_pending(a.key()),
                "a write inside untrack inside an action must still be deferred"
            );
            b.set(2);
            assert!(is_pending(b.key()));
        });
        assert_eq!(batch_depth(), 0);
        assert_eq!(pending_len(), 0);

        harness.settle();
        assert_eq!(*seen.borrow(), vec![(0, 0), (1, 2)]);
    }

    /// A panic inside `run_action` must restore the batch depth, flush
    /// whatever changed, re-raise the panic, and leave later writes
    /// immediate (no permanent deferral).
    #[test]
    fn run_action_panic_restores_depth_flushes_and_reraises() {
        let harness = Headless::new();
        let sig = rsconnect::signal(0);
        let seen = Rc::new(RefCell::new(Vec::new()));
        let seen2 = Rc::clone(&seen);
        harness.spawn_effect(move || seen2.borrow_mut().push(sig.get()));
        harness.settle();
        assert_eq!(*seen.borrow(), vec![0]);

        let outcome = catch_unwind(AssertUnwindSafe(|| {
            (FREYA_REMOTE.run_action)(&|| {
                sig.set(5);
                panic!("boom inside action");
            });
        }));
        assert!(outcome.is_err(), "the panic must be re-raised");
        assert_eq!(batch_depth(), 0, "panic must not strand the batch depth");
        assert_eq!(
            pending_len(),
            0,
            "panic must not drop pending notifications: they must be flushed"
        );

        harness.settle();
        assert_eq!(
            *seen.borrow(),
            vec![0, 5],
            "the flushed write must still be delivered after the panic"
        );

        // Depth truly restored: a later write mirrors immediately.
        sig.set(6);
        assert_eq!(pending_len(), 0, "writes outside actions must be immediate");
        harness.settle();
        assert_eq!(*seen.borrow(), vec![0, 5, 6]);

        // Nested actions: a panic in the inner action must restore the depth
        // all the way to zero through both layers.
        let outcome = catch_unwind(AssertUnwindSafe(|| {
            (FREYA_REMOTE.run_action)(&|| {
                (FREYA_REMOTE.run_action)(&|| panic!("boom inside nested action"));
            });
        }));
        assert!(outcome.is_err());
        assert_eq!(batch_depth(), 0);
        assert_eq!(pending_len(), 0);
    }

    /// A panic inside `untrack` must restore the untrack depth (exactly, for
    /// nested hooks too), re-raise, and leave subsequent subscription behavior
    /// intact (no stranded throwaway reactive context).
    #[test]
    fn untrack_panic_restores_depth_and_rethrows() {
        let harness = Headless::new();

        let outcome = catch_unwind(AssertUnwindSafe(|| {
            (FREYA_REMOTE.untrack)(&|| panic!("boom inside untrack"));
        }));
        assert!(outcome.is_err(), "the panic must be re-raised");
        assert_eq!(
            untrack_depth(),
            0,
            "panic must not strand the untrack depth"
        );

        let outcome = catch_unwind(AssertUnwindSafe(|| {
            (FREYA_REMOTE.untrack)(&|| {
                (FREYA_REMOTE.untrack)(&|| panic!("boom inside nested untrack"));
            });
        }));
        assert!(outcome.is_err());
        assert_eq!(untrack_depth(), 0, "nested untrack depths must all unwind");

        // Subscriptions still work after both panics: the throwaway reactive
        // context stack was restored, not stranded.
        let sig = rsconnect::signal(0);
        let seen = Rc::new(RefCell::new(Vec::new()));
        let seen2 = Rc::clone(&seen);
        harness.spawn_effect(move || seen2.borrow_mut().push(sig.get()));
        harness.settle();
        assert_eq!(*seen.borrow(), vec![0]);
        sig.set(1);
        harness.settle();
        assert_eq!(*seen.borrow(), vec![0, 1]);
    }

    /// Reads performed by rsconnect-internal effects must not leak a
    /// subscription into the surrounding Freya context: an rsconnect effect
    /// created inside a Freya effect body reads `b`, and changing `b` must
    /// not re-run that Freya effect, while its legitimate tracked read of
    /// `a` still does.
    #[test]
    fn internal_rsconnect_reads_do_not_leak_subscriptions() {
        let harness = Headless::new();
        let a = rsconnect::signal(0);
        let b = rsconnect::signal(0);
        let runs = Rc::new(std::cell::Cell::new(0usize));
        let runs2 = Rc::clone(&runs);
        harness.spawn_effect(move || {
            runs2.set(runs2.get() + 1);
            let _ = a.get(); // legitimate Freya tracked read -> subscribes
            // Runs immediately as an rsconnect effect: its read of `b`
            // happens with current_effect() set and must NOT subscribe the
            // surrounding Freya context.
            rsconnect::effect(move || {
                let _ = b.get();
            });
        });

        harness.settle();
        assert_eq!(runs.get(), 1);

        // The inner rsconnect effect tracked `b` on the rsconnect side; a
        // change to `b` must not re-run the Freya effect (no leaked
        // subscription to b's mirror).
        b.set(1);
        harness.settle();
        assert_eq!(
            runs.get(),
            1,
            "internal rsconnect reads must not subscribe the Freya context"
        );

        // The legitimate tracked read still subscribes.
        a.set(1);
        harness.settle();
        assert_eq!(runs.get(), 2, "tracked Freya reads must still subscribe");
    }

    /// A Freya effect that writes another rsconnect signal must terminate:
    /// the mirror write it triggers must not feed back into its own
    /// subscriptions (the infinite-loop hazard the read_signal guard exists
    /// to prevent). Exact run counts pin the termination down.
    #[test]
    fn effect_writing_other_signal_terminates_without_loop() {
        let harness = Headless::new();
        let a = rsconnect::signal(0);
        let b = rsconnect::signal(-1);
        let a_runs = Rc::new(std::cell::Cell::new(0usize));
        let a_runs2 = Rc::clone(&a_runs);
        harness.spawn_effect(move || {
            a_runs2.set(a_runs2.get() + 1);
            let av = a.get();
            b.set(av * 10);
        });
        let b_seen = Rc::new(RefCell::new(Vec::new()));
        let b_seen2 = Rc::clone(&b_seen);
        harness.spawn_effect(move || b_seen2.borrow_mut().push(b.get()));

        harness.settle();
        // Initial pass: the writer ran once; the observer saw some value.
        assert_eq!(
            a_runs.get(),
            1,
            "the writer must run exactly its first pass"
        );

        a.set(5);
        harness.settle();
        assert_eq!(
            a_runs.get(),
            2,
            "one change of `a` must produce exactly one re-run: writing `b` \n\
             must not feed back into the writer's own subscriptions"
        );
        assert_eq!(
            b_seen.borrow().last().copied(),
            Some(50),
            "the observer of `b` must see the written value"
        );
        assert_eq!(batch_depth(), 0);
        assert_eq!(pending_len(), 0);
    }

    /// Disposing a signal's scope inside an action must be safe: the mirror
    /// (and its pending write) is torn down mid-action, the flush skips the
    /// missing entry, and sibling state keeps mirroring. Driven through the
    /// hooks directly so the deferred write is staged synchronously before
    /// the disposal hits (the faithful `rsconnect::run_action` path is
    /// covered by the integration disposal scenarios).
    #[test]
    fn dispose_inside_action_is_safe_and_flush_skips_missing() {
        let harness = Headless::new();
        let (sig, scope) = rsconnect::scope_with(|| rsconnect::signal(0));
        let sibling = rsconnect::signal(0);

        let seen = Rc::new(RefCell::new(Vec::new()));
        let seen2 = Rc::clone(&seen);
        harness.spawn_effect(move || seen2.borrow_mut().push(sig.get()));
        let sib_seen = Rc::new(RefCell::new(Vec::new()));
        let sib_seen2 = Rc::clone(&sib_seen);
        harness.spawn_effect(move || sib_seen2.borrow_mut().push(sibling.get()));
        harness.settle();
        assert_eq!(*seen.borrow(), vec![0]);
        assert_eq!(*sib_seen.borrow(), vec![0]);
        assert!(is_mirrored(sig.key()));

        (FREYA_REMOTE.run_action)(&|| {
            sig.set(1); // mirror effect runs synchronously: staged as pending
            assert!(is_pending(sig.key()));
            scope.dispose(); // remove_signal: map entry + pending entry gone
            assert!(!is_mirrored(sig.key()), "disposal must remove the mirror");
            assert!(
                !is_pending(sig.key()),
                "disposal must drop the signal's pending write"
            );
            sibling.set(7); // still batched normally
            assert!(is_pending(sibling.key()));
        });
        assert_eq!(pending_len(), 0, "flush must have drained everything");

        harness.settle();
        assert_eq!(
            *seen.borrow(),
            vec![0],
            "the disposed mirror must not deliver anything further"
        );
        assert_eq!(
            *sib_seen.borrow(),
            vec![0, 7],
            "sibling state must keep mirroring after the mid-action disposal"
        );
    }

    /// `remove_remote` tears down every mirror and clears all hook state;
    /// the old signals stop notifying, and re-adding the remote restores
    /// mirroring for newly created state.
    #[test]
    fn remove_remote_tears_down_mirrors_and_readd_works() {
        let harness = Headless::new();
        let old = rsconnect::signal(0);
        let seen = Rc::new(RefCell::new(Vec::new()));
        let seen2 = Rc::clone(&seen);
        harness.spawn_effect(move || seen2.borrow_mut().push(old.get()));
        harness.settle();
        assert_eq!(*seen.borrow(), vec![0]);
        assert!(is_mirrored(old.key()));

        rsconnect::remove_remote(FREYA_REMOTE);
        assert_eq!(mirror_count(), 0, "cleanup must drop every mirror");
        assert_eq!(pending_len(), 0, "cleanup must drop every pending write");

        // The old signal still exists in rsconnect but has no mirror: writes
        // must not notify (and must not panic).
        old.set(1);
        old.set(2);
        harness.settle();
        assert_eq!(
            *seen.borrow(),
            vec![0],
            "torn-down mirrors must not deliver after remove_remote"
        );

        // Re-adding the remote restores mirroring for new state.
        rsconnect::add_remote(FREYA_REMOTE);
        let fresh = rsconnect::signal(7);
        assert!(is_mirrored(fresh.key()));
        let fresh_seen = Rc::new(RefCell::new(Vec::new()));
        let fresh_seen2 = Rc::clone(&fresh_seen);
        harness.spawn_effect(move || fresh_seen2.borrow_mut().push(fresh.get()));
        harness.settle();
        assert_eq!(*fresh_seen.borrow(), vec![7]);
        fresh.set(8);
        harness.settle();
        assert_eq!(*fresh_seen.borrow(), vec![7, 8]);
    }

    /// `create_signal` is idempotent per key (the mirror effect can re-enter
    /// it), and `flush_pending` tolerates pending keys whose mirror is gone
    /// (defensive skip for mid-action disposal races).
    #[test]
    fn create_signal_idempotent_and_flush_tolerates_dead_keys() {
        let harness = Headless::new();
        let sig = rsconnect::signal(0);
        let key = sig.key();
        assert!(is_mirrored(key));
        assert_eq!(mirror_count(), 1);

        // Re-entrant/duplicate creation must not duplicate the mirror.
        (FREYA_REMOTE.create_signal)(key);
        (FREYA_REMOTE.create_signal)(key);
        assert_eq!(
            mirror_count(),
            1,
            "duplicate create_signal must not add mirrors"
        );

        let seen = Rc::new(RefCell::new(Vec::new()));
        let seen2 = Rc::clone(&seen);
        harness.spawn_effect(move || seen2.borrow_mut().push(sig.get()));
        harness.settle();
        sig.set(1);
        harness.settle();
        assert_eq!(
            *seen.borrow(),
            vec![0, 1],
            "exactly one mirror effect must be running for the key"
        );

        // A pending key with no mirror entry must be skipped, not panicked
        // on: stage one directly, then flush.
        let (dead, dead_scope) = rsconnect::scope_with(|| rsconnect::signal(0));
        let dead_key = dead.key();
        dead_scope.dispose(); // remove_signal cleans map + pending
        assert!(!is_mirrored(dead_key));
        PENDING_WRITES.with(|p| p.borrow_mut().insert(dead_key));
        flush_pending(); // must skip the missing mirror without panicking
        assert_eq!(pending_len(), 0, "flush must drain even skipped keys");
        assert_eq!(mirror_count(), 1, "flush must not disturb live mirrors");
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
    /// drains, and the drained writes re-run subscribers once with the final
    /// value.
    #[test]
    fn scheduler_defers_remote_signal_writes_until_drained() {
        let scheduler = QueueScheduler(Rc::new(RefCell::new(Vec::new())));
        let harness = Headless::with_options(rsconnect::RemoteOptions {
            scheduler: Some(Box::new(scheduler.clone())),
        });

        let sig = rsconnect::signal(0);
        // The remote signal's creation-time first pass schedules an update
        // too; drain it so the assertions below count only the writes under
        // test. Nobody has subscribed yet, so that update changes nothing.
        scheduler.drain();

        let seen = Rc::new(RefCell::new(Vec::new()));
        let seen2 = Rc::clone(&seen);
        harness.spawn_effect(move || seen2.borrow_mut().push(sig.get()));
        harness.settle();
        assert_eq!(*seen.borrow(), vec![0], "the effect's first pass runs");

        sig.set(1);
        sig.set(2);
        assert_eq!(scheduler.len(), 2, "each write is handed to the scheduler");
        harness.settle();
        assert_eq!(
            *seen.borrow(),
            vec![0],
            "subscribers see nothing before the queue drains"
        );

        scheduler.drain();
        harness.settle();
        assert_eq!(
            *seen.borrow(),
            vec![0, 2],
            "the drained writes re-run the effect once with the final value"
        );
    }

    /// The end-of-action flush goes through the scheduler too: `run_action`
    /// stages writes and hands the scheduler one per changed node at the
    /// action's end, and the drain re-runs subscribers once with the final
    /// state.
    #[test]
    fn scheduler_receives_action_flush_at_end() {
        let scheduler = QueueScheduler(Rc::new(RefCell::new(Vec::new())));
        let harness = Headless::with_options(rsconnect::RemoteOptions {
            scheduler: Some(Box::new(scheduler.clone())),
        });

        let a = rsconnect::signal(0);
        let b = rsconnect::signal(0);
        // Drain the two creation-time updates first: the assertions below
        // count only the writes under test.
        scheduler.drain();

        let seen = Rc::new(RefCell::new(Vec::new()));
        let seen2 = Rc::clone(&seen);
        harness.spawn_effect(move || seen2.borrow_mut().push((a.get(), b.get())));
        harness.settle();
        assert_eq!(*seen.borrow(), vec![(0, 0)]);

        rsconnect::run_action(|| {
            a.set(1);
            a.set(2);
            b.set(3);
        });
        assert_eq!(
            scheduler.len(),
            2,
            "the flush hands one write per changed node to the scheduler"
        );
        harness.settle();
        assert_eq!(
            *seen.borrow(),
            vec![(0, 0)],
            "subscribers see nothing before the queue drains"
        );

        scheduler.drain();
        harness.settle();
        assert_eq!(
            *seen.borrow(),
            vec![(0, 0), (2, 3)],
            "the drained flush re-runs the effect once with the final state"
        );
    }
}
