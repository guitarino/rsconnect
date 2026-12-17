//! # rsconnect
//!
//! Our own reactive abstractions, backed by [`samara_signals`] from
//! `guitarino/samara` (branch `fix/thread-safety`).
//!
//! Nothing from samara is re-exported: every public type and function here
//! is defined in this crate and delegates to samara internally. samara's
//! types never appear in our public API, so the underlying implementation
//! can be swapped (e.g. once the thread-safety fix is merged upstream, or
//! replaced entirely) without touching downstream code.
//!
//! The exported surface mirrors samara's public interface one-to-one:
//!
//! - [`signal::Signal`] and guards, [`signal::signal`]
//! - [`computed::Computed`], [`computed::memo`], [`computed::computed`]
//! - [`effect::Effect`], [`effect::effect`], batching, [`effect::untrack`], …
//! - [`scope::Scope`], [`scope::scope`], [`scope::scoped`], …
//! - [`future::Resource`], [`future::resource`], [`future::spawn`], …
//! - [`provide_context`], [`use_context`], [`has_context`], [`has_local_context`]
//! - [`NodeKey`], [`LinkKey`], [`Location`]
//!
//! New abstractions built on top of these primitives can be added here.

mod computed;
mod context;
mod effect;
mod future;
mod scope;
mod signal;
mod types;

pub use computed::{Computed, computed, memo};
pub use context::{has_context, has_local_context, provide_context, use_context};
pub use effect::{
    Effect, EffectContextGuard, count, current_effect, end_batch, effect, effect_recursive,
    on_cleanup, serialize, start_batch, trigger, untrack,
};
pub use future::{Resource, join, poll, resource, spawn};
pub use scope::{Scope, cleanup, current_scope, root_scope, scope, scoped};
pub use signal::{Signal, SignalReadGuard, SignalWriteGuard, signal};
pub use types::{LinkKey, Location, NodeKey};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn signal_memo_effect_roundtrip() {
        let src = signal(1);
        let doubled = memo(move || src.get() * 2);
        let log = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
        let log2 = log.clone();
        let _effect = effect(move || log2.borrow_mut().push(doubled.get()));

        assert_eq!(*log.borrow(), vec![2]);
        src.set(10);
        assert_eq!(*log.borrow(), vec![2, 20]);
    }

    #[test]
    fn computed_guards_via_inference() {
        let src = signal(1);
        let doubled = memo(move || src.get() * 2);
        // read(): tracked borrow, used purely via inference/Deref
        let tracked = doubled.read();
        assert_eq!(*tracked, 2);
        // peek(): untracked borrow
        let peeked = doubled.peek();
        assert_eq!(*peeked, 2);
        src.set(5);
        assert_eq!(doubled.get(), 10);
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
        let r = resource(move || {
            let id = user_id.get();
            async move { format!("user{id}") }
        });
        futures::executor::block_on(join());
        assert_eq!(r.value.get(), Some(String::from("user1")));
        user_id.set(2);
        futures::executor::block_on(join());
        assert_eq!(r.value.get(), Some(String::from("user2")));
    }
}