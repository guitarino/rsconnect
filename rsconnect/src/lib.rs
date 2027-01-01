//! # rsconnect
//!
//! Fine-grained, signals-based reactive state for Rust. `rsconnect` wraps the
//! [samara](https://github.com/wuzekang/samara) engine with its own types:
//! nothing from samara is re-exported, every public type and function here
//! delegates to `samara_signals` internally, and no samara type appears in
//! this crate's API, so the engine can be upgraded or replaced without
//! touching downstream code.
//!
//! Reactive structs are the most convenient way to use the library. The
//! companion crate `rsconnect_macros` provides the `#[reactive]` and
//! `#[reactive_derived]` attributes:
//!
//! ```
//! use rsconnect_macros::{reactive, reactive_derived};
//!
//! #[reactive(visionary, visionary_derived)]
//! struct Visionary {
//!     name: String,
//!     last_name: String,
//! }
//!
//! #[reactive_derived(visionary_derived, visionary)]
//! trait VisionaryDerived {
//!     fn full_name(&self) -> String {
//!         format!("{} {}", *self.get_name(), *self.get_last_name())
//!     }
//! }
//!
//! fn main() {
//!     let visionary = visionary::Reactive::new(Visionary {
//!         name: "Ada".to_string(),
//!         last_name: "Lovelace".to_string(),
//!     });
//!
//!     println!("{} was a visionary", *visionary.get_full_name());
//!     // LOGS: Ada Lovelace was a visionary
//! }
//! ```
//!
//! The rest of `rsconnect` (signals, derived values, effects, scopes, async
//! resources) is there when you want to work with the primitives directly.
//! The exported surface mirrors samara's public interface one-to-one:
//!
//! - Signals: [`Signal`], [`signal`]
//! - Derived values: [`Computed`], [`ComputedRef`], [`memo`], [`computed`]
//! - Common reads: [`Readable`]
//! - Effects and batching: [`Effect`], [`effect`], [`effect_recursive`],
//!   [`run_action`], [`batch`], [`start_batch`], [`end_batch`], [`untrack`],
//!   [`trigger`]
//! - Scopes: [`Scope`], [`scope`], [`scope_with`], [`scoped`], [`cleanup`]
//! - Reactive setup: [`ReactiveSetup`] (a state factory bundled with scoped
//!   mounting; the UI bindings tie its disposal to component/entity lifetimes)
//! - Context: [`provide_context`], [`use_context`], [`has_context`], [`has_local_context`]
//! - Async: [`Resource`], [`resource`], [`scoped_future`], [`ScopedFuture`],
//!   [`ScopedTask`]
//! - Introspection: [`NodeKey`], [`LinkKey`], [`Location`], [`count`],
//!   `serialize` (with the `serde` feature)

mod computed;
mod context;
mod dispose;
mod effect;
mod future;
mod inert;
mod observe;
mod reactive_borrow;
mod reactive_setup;
mod reactive_source;
mod readable;
mod remote;
mod scope;
mod signal;
mod types;

pub use computed::{Computed, ComputedRef, computed, memo};
pub use context::{has_context, has_local_context, provide_context, use_context};
#[cfg(feature = "serde")]
pub use effect::serialize;
pub use effect::{
    Effect, EffectContextGuard, batch, count, current_effect, effect, effect_recursive, end_batch,
    on_cleanup, run_action, start_batch, trigger, untrack,
};
pub use future::{Resource, ScopedFuture, ScopedTask, resource, scoped_future};
pub use inert::{InertSync, TypeIdentity};
pub use observe::Observe;
pub use reactive_borrow::{AsBorrow, ReactiveBorrowGuard, ReactiveUnsafeInner};
pub use reactive_setup::ReactiveSetup;
pub use reactive_source::ReactiveSource;
pub use readable::Readable;
pub use remote::{
    Remote, RemoteOptions, RemoteScheduler, add_remote, add_remote_with_options, remove_remote,
    with_remote_options,
};
pub use scope::{Scope, cleanup, current_scope, root_scope, scope, scope_with, scoped};
pub use signal::{
    Signal, SignalReadGuard, SignalUnsafeWriteGuard, SignalWriteGuard, read_signal_by_key, signal,
};
pub use types::{LinkKey, Location, NodeKey};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn signal_memo_effect_roundtrip() {
        struct Thing {
            value: i32,
        }

        let src = signal(Thing { value: 1 });

        let doubled = memo(move || src.read().value * 2);
        let tripled = memo(move || src.read().value * 3);

        let log = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
        let log2 = log.clone();

        let _effect = effect(move || {
            log2.borrow_mut()
                .push(src.read().value + *doubled.read() + *tripled.read());
        });

        assert_eq!(*log.borrow(), vec![6]);
        src.update(|src| src.value = 10);
        assert_eq!(*log.borrow(), vec![6, 60]);
    }

    #[test]
    fn computed_guards_via_inference() {
        let src = signal(1);
        let doubled = memo(move || src.get() * 2);
        // read(): tracked borrow, used purely via inference/Deref. The guard
        // must be dropped before a dependency changes: samara refuses to
        // recompute a computed while one of its guards is held.
        {
            let tracked = doubled.read();
            assert_eq!(*tracked, 2);
        }
        // peek(): untracked borrow
        {
            let peeked = doubled.peek();
            assert_eq!(*peeked, 2);
        }
        src.set(5);
        assert_eq!(doubled.get(), 10);
    }

    #[test]
    fn computed_ref_is_nameable() {
        let src = signal(1);
        let doubled = memo(move || src.get() * 2);
        // The guard can be spelled in type position and bound to a local.
        let r: ComputedRef<'_, i32> = doubled.read();
        assert_eq!(*r, 2);
        let p: ComputedRef<'_, i32> = doubled.peek();
        assert_eq!(*p, 2);
        // Multiple guards on the same computed are fine.
        assert_eq!(*doubled.read() + *doubled.peek(), 4);
    }

    #[test]
    #[should_panic(
        expected = "Cannot borrow signal as writable while already borrowed as readable"
    )]
    fn bound_read_guard_blocks_writes() {
        let s = signal(1);
        // The guard is bound to a local: its Drop (which releases the read
        // borrow) runs at the END OF THE SCOPE, so the borrow is held across
        // the set() below.
        let _guard = s.read();
        // set() runs borrow_write_check() -> panics while the guard lives.
        s.set(2);
    }

    #[test]
    fn temporary_read_guards_do_not_block_writes() {
        let s = signal(1);
        // Temporary guard: Drop runs at the end of this STATEMENT, so the
        // read borrow is released before the set() below.
        assert_eq!(*s.read(), 1);
        s.set(2);
        // Same for expressions like `*s.read() + *s.read()`: both temporaries
        // drop at the end of the statement; stacked read borrows are allowed
        // anyway (Reading(count)).
        assert_eq!(*s.read() + *s.read(), 4);
        s.update(|v| *v += 1);
        assert_eq!(s.get(), 3);
    }

    #[test]
    #[should_panic(
        expected = "Cannot borrow signal as readable while already borrowed as writable"
    )]
    fn nested_change_panics_without_batch() {
        let price = signal(10);
        let sold = signal(2);
        let log = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
        let l2 = log.clone();
        let _e = effect(move || l2.borrow_mut().push(price.get() + sold.get()));
        assert_eq!(*log.borrow(), vec![12]);

        // Outer write on `price` holds its node in Writing state for the
        // duration of the closure; the inner `sold.set` notifies SYNCHRONOUSLY
        // (batch_depth == 0), the effect re-runs and reads `price` -> panic.
        price.update(|_p| {
            sold.set(5);
        });
    }

    #[test]
    fn run_action_batches_nested_changes() {
        let price = signal(10);
        let sold = signal(2);
        let log = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
        let l2 = log.clone();
        let _e = effect(move || l2.borrow_mut().push(price.get() + sold.get()));
        assert_eq!(*log.borrow(), vec![12]);

        // Same nested change, wrapped in an action: the inner notify is
        // deferred, both writes complete, and the effect flushes ONCE at the
        // end of the action with a consistent state (10 + 8 = 18).
        run_action(|| {
            price.update(|_p| {
                sold.set(7);
                sold.update(|v| *v += 1);
            });
        });

        assert_eq!(*log.borrow(), vec![12, 18]);
    }

    #[test]
    fn run_action_returns_closure_result() {
        let s = signal(1);
        let out = run_action(|| {
            s.update(|v| *v += 41);
            s.get()
        });
        assert_eq!(out, 42);
    }

    #[test]
    fn guards_and_writes() {
        let s = signal(1);
        {
            let mut guard = s.write();
            *guard += 1;
        }
        assert_eq!(s.get(), 2);

        let read = s.read();
        assert_eq!(*read, 2);
        assert_eq!(s.get_untracked(), 2);

        let flag = signal(true);
        flag.toggle();
        assert!(!flag.get());
    }

    #[test]
    fn unsafe_write_guard_mutates_silently() {
        let s = signal(1);
        {
            // SAFETY: single-threaded test; the node stays alive and nothing
            // else touches `s` while the guard lives.
            let mut guard = unsafe { s.get_mut_unchecked() };
            *guard += 41;
            assert_eq!(*guard, 42);
        }
        // The in-place write is visible to later reads...
        assert_eq!(s.get(), 42);
        // ...and no borrow bookkeeping was left behind: checked writes still
        // work afterwards.
        s.set(7);
        assert_eq!(s.get(), 7);
    }

    #[test]
    fn scope_disposes_children() {
        let disposed = std::rc::Rc::new(std::cell::Cell::new(false));
        let flag = disposed.clone();
        let scope_handle = scope(|| {
            let _inner = signal(1);
            on_cleanup(move || flag.set(true));
        });
        assert!(!disposed.get());
        scope_handle.dispose();
        assert!(disposed.get());
    }

    #[test]
    fn nested_dispose_during_purge_is_deferred() {
        // A signal value owns a scope-disposing Drop (like a nested reactive
        // struct inside a signal). Disposing the outer scope drops the value
        // mid-purge; the nested dispose must be deferred, not re-enter samara.
        let baseline = count();
        let inner = scope(|| {
            let _s = signal(1);
        });
        struct Disposer(scope::Scope);
        impl Drop for Disposer {
            fn drop(&mut self) {
                self.0.dispose();
            }
        }
        let outer = scope(move || {
            let _holder = signal(Disposer(inner));
        });
        outer.dispose();
        assert_eq!(count(), baseline);
    }

    #[test]
    fn thread_exit_cleans_up_undisposed_graph() {
        // The thread-exit cleanup (dispose.rs) runs while the reactive system
        // is still alive, so even an undisposed scope's on_cleanup callback
        // fires when its thread ends.
        static CLEANUPS: std::sync::Mutex<usize> = std::sync::Mutex::new(0);
        std::thread::spawn(|| {
            scope(|| {
                let _s = signal(1);
                on_cleanup(|| *CLEANUPS.lock().unwrap() += 1);
            });
            // Scope never disposed explicitly; thread exit must clean it up.
        })
        .join()
        .ok();
        assert_eq!(*CLEANUPS.lock().unwrap(), 1);
    }

    #[test]
    fn context_roundtrip() {
        scope(|| {
            provide_context(7i32);
            assert!(has_context::<i32>());
            assert!(has_local_context::<i32>());
            assert_eq!(use_context::<i32>(), Some(7));
            scope(|| {
                assert_eq!(use_context::<i32>(), Some(7));
            });
        });
        assert_eq!(use_context::<i32>(), None);
    }

    #[test]
    fn untrack_suspends_tracking() {
        let src = signal(1);
        let aux = signal(10);
        let log = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
        let log2 = log.clone();
        let _e = effect(move || {
            let tracked = src.get();
            untrack(|| log2.borrow_mut().push((tracked, aux.get())));
        });
        assert_eq!(*log.borrow(), vec![(1, 10)]);
        aux.set(20); // untracked: effect must NOT re-run
        assert_eq!(*log.borrow(), vec![(1, 10)]);
        src.set(2);
        assert_eq!(*log.borrow(), vec![(1, 10), (2, 20)]);
    }

    #[test]
    fn resource_refetches() {
        let user_id = signal(1);
        // A spawner that runs each fetch to completion inline.
        let r = resource(futures::executor::block_on, move || {
            let id = user_id.get();
            async move { format!("user{id}") }
        });
        assert_eq!(r.value.get(), Some(String::from("user1")));
        user_id.set(2);
        assert_eq!(r.value.get(), Some(String::from("user2")));
    }

    #[test]
    fn readable_accepts_signals_and_computeds() {
        fn read_twice(src: impl Readable<Value = i32>) -> i32 {
            src.get() + src.with(|v| *v)
        }

        let s = signal(3);
        let c = memo(move || s.get() * 2);
        assert_eq!(read_twice(s), 6);
        assert_eq!(read_twice(c), 12);

        // Untracked reads through the trait do not subscribe the effect.
        let log = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
        let log2 = log.clone();
        let aux = signal(10);
        let _e = effect(move || {
            let tracked = s.get();
            log2.borrow_mut()
                .push((tracked, aux.with_untracked(|v| *v)));
        });
        assert_eq!(*log.borrow(), vec![(3, 10)]);
        aux.set(20); // untracked: the effect must NOT re-run
        assert_eq!(*log.borrow(), vec![(3, 10)]);
    }

    #[test]
    fn batch_flushes_once_and_returns_value() {
        let a = signal(1);
        let b = signal(2);
        let runs = std::rc::Rc::new(std::cell::Cell::new(0));
        let runs2 = runs.clone();

        let _e = effect(move || {
            let _ = a.get() + b.get();
            runs2.set(runs2.get() + 1);
        });
        assert_eq!(runs.get(), 1);

        let sum = batch(|| {
            a.set(10);
            b.set(20);
            a.get_untracked() + b.get_untracked()
        });
        assert_eq!(sum, 30);
        assert_eq!(runs.get(), 2); // flushed once for both writes
    }

    #[test]
    fn scoped_future_cancels_with_its_scope() {
        // A future that would never complete on its own.
        let (_result, scope_handle) = scope_with(|| scoped_future(std::future::pending::<()>()));
        // Disposing the scope cancels the future: it resolves to `None`.
        scope_handle.dispose();
        assert_eq!(futures::executor::block_on(_result), None::<()>);
    }

    #[test]
    fn run_action_panic_still_notifies_committed_changes() {
        let count = signal(0);

        let log = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
        let log2 = log.clone();

        let _effect = effect(move || {
            log2.borrow_mut().push(count.get());
        });
        assert_eq!(*log.borrow(), vec![0]);

        // The action panics after committing a write. The panic is re-raised,
        // but the committed change must still notify: dependents observe the
        // state the action left behind instead of staying stale forever.
        let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            run_action(|| {
                count.set(3);
                panic!("boom");
            });
        }));
        assert!(outcome.is_err());

        assert_eq!(*log.borrow(), vec![0, 3]);

        // The graph stays usable: later writes notify as usual.
        count.set(4);
        assert_eq!(*log.borrow(), vec![0, 3, 4]);
    }
}
