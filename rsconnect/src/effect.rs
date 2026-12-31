//! Effects, batching, tracking control, and system introspection.
//!
//! Wraps `samara_signals::{Effect, EffectContextGuard, batch, count, effect,
//! end_batch, on_cleanup, effect_recursive, serialize, start_batch, trigger,
//! untrack, current_effect}`.

use crate::types::NodeKey;
use std::marker::PhantomData;

/// A reactive side effect: runs immediately in a tracking context, subscribes
/// to whatever it reads, and re-runs when those values change. It is a `Copy`
/// handle; disposing the effect (or the scope that owns it) stops it.
///
/// Wraps [`samara_signals::Effect`](https://github.com/wuzekang/samara).
#[derive(Clone, Copy)]
pub struct Effect {
    inner: samara_signals::Effect,
}

impl Effect {
    pub(crate) fn from_inner(inner: samara_signals::Effect) -> Self {
        Self { inner }
    }
}

impl std::fmt::Debug for Effect {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        std::fmt::Debug::fmt(&self.inner, f)
    }
}

impl Effect {
    /// Create an effect, recording the caller's location as its creation
    /// location. The [`effect`] function is the usual entry point.
    ///
    /// Wraps [`samara_signals::Effect::new`](https://github.com/wuzekang/samara).
    #[track_caller]
    pub fn new<F: FnMut() + 'static>(effect: F) -> Self {
        crate::dispose::note_thread_usage();
        Self::from_inner(samara_signals::Effect::new(effect))
    }

    /// Like [`Effect::new`], but the effect re-runs until the graph settles
    /// when its body writes a signal it depends on (cascade to fixpoint)
    /// instead of deferring the invalidation.
    ///
    /// Wraps [`samara_signals::Effect::new_cascade`](https://github.com/wuzekang/samara).
    #[track_caller]
    pub fn new_cascade<F: FnMut() + 'static>(effect: F) -> Self {
        crate::dispose::note_thread_usage();
        Self::from_inner(samara_signals::Effect::new_cascade(effect))
    }

    /// Dispose this effect: it stops re-running and its nodes leave the
    /// graph. Runs through [`Scope::dispose`](crate::Scope::dispose), so a
    /// nested dispose request is deferred until the current purge completes.
    pub fn dispose(&self) {
        crate::dispose::dispose_node(self.inner.key());
    }

    /// The raw node key identifying this effect.
    ///
    /// Wraps [`samara_signals::Effect::key`](https://github.com/wuzekang/samara).
    pub fn key(&self) -> NodeKey {
        NodeKey::from_inner(self.inner.key())
    }

    /// Enters this effect's tracking context, returning a guard that
    /// restores the previous context on drop. While the guard is alive,
    /// signal reads subscribe to this effect and reactive values are scoped
    /// to it.
    ///
    /// Wraps [`samara_signals::Effect::enter_context`](https://github.com/wuzekang/samara).
    pub fn enter_context(&self) -> EffectContextGuard {
        EffectContextGuard {
            _inner: self.inner.enter_context(),
            _marker: PhantomData,
        }
    }
}

/// Restores the reactive tracking context when dropped.
///
/// Created by [`Effect::enter_context`]. Wraps
/// [`samara_signals::EffectContextGuard`](https://github.com/wuzekang/samara).
pub struct EffectContextGuard {
    // Held only for its `Drop` impl: dropping the samara guard restores the
    // previous tracking context. Never read otherwise.
    _inner: samara_signals::EffectContextGuard,
    _marker: PhantomData<*const ()>,
}

/// Create an effect that re-runs on dependency changes: the closure runs
/// immediately in a tracking context, subscribes to whatever it reads, and
/// re-runs when those values change. [`Effect::dispose`] stops it.
///
/// Wraps [`samara_signals::effect`](https://github.com/wuzekang/samara).
///
/// # Examples
///
/// ```
/// use rsconnect::{effect, signal};
///
/// let count = signal(0);
/// effect(move || println!("Counter value: {}", count.get()));
/// // LOGS: Counter value: 0
///
/// count.set(1);
/// // LOGS: Counter value: 1
/// ```
#[track_caller]
pub fn effect<F: FnMut() + 'static>(effect: F) -> Effect {
    crate::dispose::note_thread_usage();
    Effect::from_inner(samara_signals::effect(effect))
}

/// Create an effect whose self-writes cascade: when its body writes a
/// signal it depends on, it re-runs until the graph settles.
///
/// Wraps [`samara_signals::effect_recursive`](https://github.com/wuzekang/samara).
#[track_caller]
pub fn effect_recursive<F: FnMut() + 'static>(effect: F) -> Effect {
    crate::dispose::note_thread_usage();
    Effect::from_inner(samara_signals::effect_recursive(effect))
}

/// Run `f` immediately as a tracked reactive operation.
///
/// Wraps [`samara_signals::trigger`](https://github.com/wuzekang/samara).
#[track_caller]
pub fn trigger<F: Fn() + 'static>(f: F) {
    crate::dispose::note_thread_usage();
    samara_signals::trigger(f);
}

/// Run `f` without dependency tracking: signal reads inside `f` do not
/// subscribe the current effect or scope. The current scope is preserved,
/// so reactive values created inside `f` are still owned by the enclosing
/// scope; only tracking is suspended. Use it when a reaction modifies a
/// value it reads, so the modification cannot re-trigger the reaction in a
/// loop.
///
/// Wraps [`samara_signals::untrack`](https://github.com/wuzekang/samara).
///
/// # Examples
///
/// ```
/// use rsconnect::{effect, signal, untrack};
///
/// let first_name = signal("John");
/// let last_name = signal("Smith");
///
/// effect(move || {
///     // `first_name` is read untracked, so changing it does not re-run the effect.
///     let first = untrack(|| first_name.get());
///     println!("{} {}", first, last_name.get());
/// });
/// // LOGS: John Smith
///
/// first_name.set("Kevin");
/// // (nothing is logged)
///
/// last_name.set("Doe");
/// // LOGS: Kevin Doe
/// ```
pub fn untrack<F, R>(f: F) -> R
where
    F: FnOnce() -> R,
{
    samara_signals::untrack(|| crate::remote::untrack_remotes(f))
}

/// Returns the effect that is currently tracking signal reads, if any.
///
/// Inside an effect body this is that effect. Inside a plain scope it is
/// the scope node. Outside any reactive context it is `None`.
///
/// Wraps [`samara_signals::current_effect`](https://github.com/wuzekang/samara).
pub fn current_effect() -> Option<Effect> {
    samara_signals::current_effect().map(Effect::from_inner)
}

/// Register a callback for the end of the current execution session.
///
/// Inside an effect, cleanup callbacks fire at the end of each run, right
/// before the next re-run, and once more when the effect is disposed. Inside
/// a scope, they fire in reverse registration order when the scope is
/// disposed: by an explicit [`Scope::dispose`](crate::Scope::dispose), by
/// the disposal of an enclosing scope or effect, or, if it is never disposed
/// explicitly, by the thread-exit cleanup when the thread that created it
/// ends. That cleanup runs while the reactive system is still alive, so
/// callbacks fire normally; write them to be safe at thread exit.
///
/// Wraps [`samara_signals::on_cleanup`](https://github.com/wuzekang/samara).
///
/// # Panics
///
/// Panics if called outside any reactive scope (effect or scope).
///
/// # Examples
///
/// ```
/// use rsconnect::{effect, on_cleanup, signal};
///
/// let a = signal(100);
///
/// let handle = effect(move || {
///     let value = a.get();
///     println!("setup {}", value);
///     on_cleanup(move || println!("cleanup {}", value));
/// });
/// // LOGS: setup 100
///
/// a.set(200);
/// // LOGS: cleanup 100
/// // LOGS: setup 200
///
/// handle.dispose();
/// // LOGS: cleanup 200
/// ```
pub fn on_cleanup<F: FnOnce() + 'static>(f: F) {
    samara_signals::on_cleanup(f);
}

/// Begin a batch: notifications are deferred until [`end_batch`]. Batches
/// are depth-counted; only the outermost one flushes. Manual batching does
/// not chain to registered remotes (not every remote supports it); use
/// [`run_action`] or [`batch`] for a transaction that batches both sides.
///
/// Wraps [`samara_signals::start_batch`](https://github.com/wuzekang/samara).
pub fn start_batch() {
    samara_signals::start_batch();
}

/// End the current batch, flushing deferred notifications if this is the
/// outermost one. Like [`start_batch`], this does not chain to remotes; use
/// [`run_action`] or [`batch`] for a remote-aware transaction.
///
/// Wraps [`samara_signals::end_batch`](https://github.com/wuzekang/samara).
pub fn end_batch() {
    samara_signals::end_batch();
}

/// Run `f` inside a batch (an "action"): notifications triggered by
/// mutations inside `f` are deferred until `f` returns, so effects observe
/// one consistent state and flush exactly once. Batches are depth-counted;
/// only the outermost one flushes. The closure's return value passes
/// through.
///
/// An alias for [`run_action`]: the two are the same function, batching
/// rsconnect and chaining every registered remote so each side flushes once.
///
/// # Examples
///
/// ```
/// use rsconnect::{batch, effect, signal};
///
/// let a = signal(1);
/// let b = signal(2);
///
/// effect(move || println!("{} + {} = {}", a.get(), b.get(), a.get() + b.get()));
/// // LOGS: 1 + 2 = 3
///
/// batch(|| {
///     a.set(10);
///     b.set(20);
/// });
/// // LOGS: 10 + 20 = 30 (the effect runs once)
/// ```
pub fn batch<F, R>(f: F) -> R
where
    F: FnOnce() -> R,
{
    run_action(f)
}

/// Run `f` inside a batch (an "action"): notifications triggered by
/// mutations inside `f` are deferred until the action completes, so effects
/// observe a consistent state and flush exactly once. Batches are
/// depth-counted, so nested calls compose: only the outermost one flushes.
/// The closure's return value passes through.
///
/// Built on [`samara_signals::batch`](https://github.com/wuzekang/samara) and
/// chained through every registered [`Remote`](crate::Remote), so remote
/// systems defer their notifications too and flush once with a consistent
/// state. [`batch`] is an alias. Prefer this over manual batching
/// ([`start_batch`]/[`end_batch`]).
///
/// # Panics
///
/// If `f` panics, changes it already committed still notify their
/// subscribers: the panic is caught, the graph flushes so dependents observe
/// exactly the state the action left behind, and the panic is re-raised.
/// A mutation that panicked halfway may have left its node partially
/// applied; its own dependents were never queued, so they refresh on the
/// next write to that node.
///
/// # Examples
///
/// ```
/// use rsconnect::{effect, run_action, signal};
///
/// let count = signal(0);
///
/// effect(move || println!("Counter value: {}", count.get()));
/// // LOGS: Counter value: 0
///
/// count.set(1);
/// // LOGS: Counter value: 1 (each write notifies on its own)
///
/// count.set(2);
/// // LOGS: Counter value: 2
///
/// run_action(|| {
///     count.set(3);
///     count.set(4);
///     println!("Inside action, all changes batched.");
/// });
/// // LOGS: Inside action, all changes batched.
/// // LOGS: Counter value: 4 (the effect runs once)
/// ```
pub fn run_action<F, R>(f: F) -> R
where
    F: FnOnce() -> R,
{
    // The rsconnect batch runs inside every remote's batch hook, so the
    // remote systems defer their notifications until the rsconnect graph has
    // fully flushed: effects on both sides run once, with a consistent state.
    crate::remote::run_action_remotes(|| {
        samara_signals::start_batch();
        // A panic must not strand the notifications for changes that already
        // committed: catch it, flush the graph as usual so dependents observe
        // the committed state, then re-raise. `flush` is panic-safe (its guard
        // keeps the queue consistent when an effect panics mid-flush), and
        // `end_batch` has already decremented the batch depth by then, so
        // neither path leaks it.
        let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(f));
        samara_signals::end_batch();
        match outcome {
            Ok(value) => value,
            Err(payload) => std::panic::resume_unwind(payload),
        }
    })
}

/// Returns the current counts of `(nodes, links)` in the reactive system.
/// Useful for verifying that disposal returns the graph to its baseline.
///
/// Wraps [`samara_signals::count`](https://github.com/wuzekang/samara).
pub fn count() -> (usize, usize) {
    samara_signals::count()
}

/// Serialize the reactive graph to a JSON string (debug builds include
/// node kinds and creation locations).
///
/// Available with the `serde` feature.
///
/// Wraps [`samara_signals::serialize`](https://github.com/wuzekang/samara).
#[cfg(feature = "serde")]
pub fn serialize() -> String {
    samara_signals::serialize()
}
