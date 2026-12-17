//! # rsconnect
//!
//! Wrapper crate around [`samara_signals`], the reactive signals library from
//! `guitarino/samara` (branch `fix/thread-safety`).
//!
//! This crate re-exports the full public interface of `samara-signals` so
//! downstream code depends on `rsconnect` rather than on `samara-signals`
//! directly. Once the thread-safety fix is merged upstream, only the
//! dependency declaration in `Cargo.toml` needs to change.
//!
//! New abstractions built on top of the samara primitives can be added here
//! over time.

// Reactive state
pub use samara_signals::{Signal, SignalReadGuard, SignalWriteGuard, signal};

// Derived values
pub use samara_signals::{Computed, computed, memo};

// Effects, batching, and tracking control
pub use samara_signals::{
    Effect, EffectContextGuard, count, current_effect, effect, effect_recursive, end_batch,
    on_cleanup, serialize, start_batch, trigger, untrack,
};

// Scopes and disposal
pub use samara_signals::{Scope, cleanup, current_scope, root_scope, scope, scoped};

// Async resources and executor
pub use samara_signals::{Resource, join, poll, resource, spawn};

// Context / dependency injection
pub use samara_signals::{has_context, has_local_context, provide_context, use_context};

// Graph key types
pub use samara_signals::{LinkKey, NodeKey};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn signal_memo_effect_roundtrip() {
        struct Thing {
            val: String,
        };
        let src2 = signal(Thing {
            val: "100".to_string(),
        });
        let thing = &src2.read().val;

        assert_eq!(thing)

        let mut thing2 = src2.write();
        thing2.val = "200".to_string();

        // let src = signal(1);
        // let doubled = memo(move || src.get() * 2);
        // let log = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
        // let log2 = log.clone();
        // let _effect = effect(move || log2.borrow_mut().push(doubled.get()));

        // assert_eq!(*log.borrow(), vec![2]);
        // src.set(10);
        // assert_eq!(*log.borrow(), vec![2, 20]);
    }
}
