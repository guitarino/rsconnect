//! Hierarchical scopes and disposal.
//!
//! Wraps `samara_signals::{Scope, cleanup, current_scope, root_scope, scope,
//! scoped}`.

use crate::types::{Location, NodeKey};

/// A scope: owns every reactive primitive (signals, computeds, effects,
/// nested scopes) created within it; [`Scope::dispose`] cleans them all up.
/// Disposal cascades down the tree: dropping an outer scope disposes
/// everything nested inside.
///
/// Wraps [`samara_signals::Scope`](https://github.com/wuzekang/samara).
#[derive(Clone, Copy)]
pub struct Scope {
    inner: samara_signals::Scope,
}

impl Scope {
    pub(crate) fn from_inner(inner: samara_signals::Scope) -> Self {
        Self { inner }
    }

    /// Reconstruct a scope handle from a node key.
    ///
    /// Wraps [`samara_signals::Scope::new`](https://github.com/wuzekang/samara).
    pub fn new(node: NodeKey) -> Self {
        Self {
            inner: samara_signals::Scope::new(node.to_inner()),
        }
    }

    /// The raw node key identifying this scope.
    ///
    /// Wraps [`samara_signals::Scope::key`](https://github.com/wuzekang/samara).
    pub fn key(&self) -> NodeKey {
        NodeKey::from_inner(self.inner.key())
    }

    /// Run `f` once in a new scope, recording `caller` as its creation
    /// location. The [`scope`] function is the usual entry point and
    /// captures the caller automatically.
    ///
    /// Wraps [`samara_signals::Scope::run`](https://github.com/wuzekang/samara).
    pub fn run<F: FnOnce() + 'static>(f: F, caller: Location) -> Self {
        crate::dispose::note_thread_usage();
        Self::from_inner(samara_signals::Scope::run(f, caller))
    }

    /// Dispose this scope: clean up everything it owns, cascading to nested
    /// scopes and effects. A nested dispose request made during the purge is
    /// deferred until it completes.
    ///
    /// Wraps [`samara_signals::Scope::dispose`](https://github.com/wuzekang/samara).
    pub fn dispose(&self) {
        crate::dispose::dispose_node(self.inner.key());
    }
}

impl std::fmt::Debug for Scope {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        std::fmt::Debug::fmt(&self.inner, f)
    }
}

impl PartialEq for Scope {
    fn eq(&self, other: &Self) -> bool {
        self.inner == other.inner
    }
}

impl Eq for Scope {}

impl PartialOrd for Scope {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for Scope {
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        self.inner.cmp(&other.inner)
    }
}

impl std::hash::Hash for Scope {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        std::hash::Hash::hash(&self.inner, state);
    }
}

/// Run pending cleanup for the reactive system.
///
/// Wraps [`samara_signals::cleanup`](https://github.com/wuzekang/samara).
pub fn cleanup() {
    samara_signals::cleanup();
}

/// Returns the scope current at this moment (the innermost scope or effect
/// being executed). Outside any reactive execution this is the root scope.
///
/// Wraps [`samara_signals::current_scope`](https://github.com/wuzekang/samara).
pub fn current_scope() -> Scope {
    Scope::from_inner(samara_signals::current_scope())
}

/// The root scope every other scope descends from.
///
/// Wraps [`samara_signals::root_scope`](https://github.com/wuzekang/samara).
pub fn root_scope() -> Scope {
    Scope::from_inner(samara_signals::root_scope())
}

/// Creates a new scope and executes `f` within it. Everything created
/// during `f` (signals, derived values, effects, nested scopes) is owned by
/// the returned scope.
///
/// Wraps [`samara_signals::scope`](https://github.com/wuzekang/samara).
///
/// # Examples
///
/// ```
/// use rsconnect::{count, on_cleanup, scope, signal};
///
/// let baseline = count();
///
/// let handle = scope(|| {
///     let _secret = signal(42);
///     on_cleanup(|| println!("scope cleaned up"));
/// });
/// // (nothing is logged yet)
///
/// handle.dispose();
/// // LOGS: scope cleaned up
///
/// assert_eq!(count(), baseline); // the graph is back to its baseline
/// ```
#[track_caller]
pub fn scope<F: FnOnce() + 'static>(f: F) -> Scope {
    crate::dispose::note_thread_usage();
    Scope::from_inner(samara_signals::scope(f))
}

/// Like [`scope`], but returns the result of `f` together with the new
/// scope, so values created inside can be handed back to the caller.
///
/// `f` runs exactly once, synchronously, inside the new scope; everything
/// it creates (signals, computeds, effects, nested scopes) is owned by the
/// returned [`Scope`] and disposed by [`Scope::dispose`].
///
/// Built on [`samara_signals::scope`](https://github.com/wuzekang/samara).
#[track_caller]
pub fn scope_with<T: 'static, F: FnOnce() -> T + 'static>(f: F) -> (T, Scope) {
    crate::dispose::note_thread_usage();
    let holder = std::rc::Rc::new(std::cell::RefCell::new(None));
    let inner = std::rc::Rc::clone(&holder);
    let scope = Scope::from_inner(samara_signals::scope(move || {
        *inner.borrow_mut() = Some(f());
    }));
    let value = holder
        .borrow_mut()
        .take()
        .expect("scope_with closure ran synchronously");
    (value, scope)
}

/// Creates a closure that executes a function within a new child scope each
/// time it is called.
///
/// The parent scope is captured when this function is called, not when the
/// returned closure is executed, so the child scope is always created under
/// the correct parent even if the current scope changes by call time.
///
/// Wraps [`samara_signals::scoped`](https://github.com/wuzekang/samara).
#[track_caller]
pub fn scoped<T, U>(f: impl Fn(T) -> U + 'static) -> impl Fn(T) -> (U, Scope)
where
    T: 'static,
{
    crate::dispose::note_thread_usage();
    let inner = samara_signals::scoped(f);
    move |t| {
        let (result, scope) = inner(t);
        (result, Scope::from_inner(scope))
    }
}
