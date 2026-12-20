//! Async resources and scope-bound futures.
//!
//! Wraps `samara_signals::{Resource, ScopedFuture, ScopedTask, resource,
//! scoped_future}`.

use crate::signal::Signal;
use std::future::Future;
use std::pin::Pin;
use std::task::{Context, Poll};

/// A reactive async value: re-fetches whenever signals read inside the
/// fetch closure change.
///
/// The closure runs synchronously on every (re)fetch, and the signal reads
/// inside it are tracked, so they become the resource's dependencies. The
/// fetch future is bound to the current scope and handed to the spawner
/// supplied to [`resource`]; when a dependency changes again (or the scope
/// is disposed), the in-flight future is cancelled, so a stale result is
/// never written.
///
/// While re-fetching, `value` keeps the previous result and `loading` is
/// `true`. Errors are not modeled: make `Output` a `Result` when a fetch can
/// fail.
///
/// Built from [`samara_signals::Resource`](https://github.com/wuzekang/samara)
/// by [`resource`]. Both fields are ordinary [`Signal`]s, so effects and
/// derived values can read them.
pub struct Resource<T> {
    pub value: Signal<Option<T>>,
    pub loading: Signal<bool>,
}

impl<T> Clone for Resource<T> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<T> Copy for Resource<T> {}

impl<T> std::fmt::Debug for Resource<T> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Resource")
            .field("value", &self.value)
            .field("loading", &self.loading)
            .finish()
    }
}

/// An executor-agnostic future bound to the [`Scope`](crate::Scope) that
/// created it.
///
/// On every poll, the current scope is restored to the captured scope, so
/// `use_context`, `on_cleanup`, and newly created reactive values belong to
/// it across `.await` points. When the owning scope is disposed (or an
/// enclosing effect re-runs), the future is cancelled immediately: the inner
/// future is dropped and the future resolves to `None`.
///
/// Wraps [`samara_signals::ScopedFuture`](https://github.com/wuzekang/samara).
pub struct ScopedFuture<F> {
    inner: samara_signals::ScopedFuture<F>,
}

impl<F> ScopedFuture<F> {
    /// Wrap `future` so it runs inside the current reactive
    /// [`Scope`](crate::Scope) and cancels automatically when that scope is
    /// disposed. [`scoped_future`] is the usual entry point.
    ///
    /// Wraps [`samara_signals::ScopedFuture::new`](https://github.com/wuzekang/samara).
    pub fn new(future: F) -> Self
    where
        F: Future,
    {
        Self {
            inner: samara_signals::ScopedFuture::new(future),
        }
    }
}

impl<F: Future> Future for ScopedFuture<F> {
    type Output = Option<F::Output>;

    fn poll(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Self::Output> {
        // samara boxes the inner future, so the wrapper and the wrapped
        // future are always `Unpin`; `get_mut` and `Pin::new` are safe.
        let this = self.get_mut();
        Pin::new(&mut this.inner).poll(cx)
    }
}

/// Wrap `future` in a [`ScopedFuture`] bound to the current reactive
/// [`Scope`](crate::Scope).
///
/// The returned future preserves the current scope across `.await` points
/// and automatically cancels (resolving to `None`) when the scope is disposed
/// or an enclosing effect re-runs. Pass it to any single-threaded executor
/// (for example `tokio::task::spawn_local`,
/// `wasm_bindgen_futures::spawn_local`, or `futures::executor::block_on`).
///
/// Wraps [`samara_signals::scoped_future`](https://github.com/wuzekang/samara).
pub fn scoped_future<F: Future>(future: F) -> ScopedFuture<F> {
    ScopedFuture::new(future)
}

/// A type-erased unit future handed to the spawner supplied to [`resource`].
///
/// It is already bound to the resource's scope and cancels with it; poll it
/// from any single-threaded executor.
///
/// Wraps [`samara_signals::ScopedTask`](https://github.com/wuzekang/samara).
pub struct ScopedTask {
    inner: samara_signals::ScopedTask,
}

impl Future for ScopedTask {
    type Output = ();

    fn poll(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<()> {
        // samara boxes the inner future, so the wrapper and the wrapped
        // task are always `Unpin`; `get_mut` and `Pin::new` are safe.
        let this = self.get_mut();
        Pin::new(&mut this.inner).poll(cx)
    }
}

/// Create a [`Resource`] that re-fetches whenever signals read in `func`
/// change. The closure runs synchronously on every (re)fetch; the signals it
/// reads become dependencies. A dependency change (or disposal of the
/// current scope) cancels the in-flight future and refetches, so a stale
/// result is never written.
///
/// The fetch future is bound to the current scope and handed to `spawner`,
/// which decides how it is driven: pass it to any single-threaded executor
/// (`tokio::task::spawn_local`, `wasm_bindgen_futures::spawn_local`, a custom
/// event loop), or run it inline with
/// `futures::executor::block_on(task)` for synchronous fetching. If your
/// application uses one runtime, wrap `resource` once in a small helper so
/// callers don't pass the spawner repeatedly.
///
/// Wraps [`samara_signals::resource`](https://github.com/wuzekang/samara).
///
/// # Examples
///
/// ```
/// use rsconnect::{resource, signal};
///
/// let user_id = signal(1);
///
/// // A spawner that runs each fetch to completion inline.
/// let user = resource(futures::executor::block_on, move || {
///     let id = user_id.get(); // tracked: becomes a dependency
///     async move { format!("user{id}") }
/// });
///
/// assert_eq!(user.value.get(), Some("user1".to_string()));
///
/// user_id.set(2); // triggers a refetch
/// assert_eq!(user.value.get(), Some("user2".to_string()));
/// ```
pub fn resource<Spawn, Func, Fut, Output>(spawner: Spawn, func: Func) -> Resource<Output>
where
    Spawn: Fn(ScopedTask) + 'static,
    Func: Fn() -> Fut + 'static,
    Fut: Future<Output = Output> + 'static,
    Output: 'static,
{
    crate::dispose::note_thread_usage();
    let inner = samara_signals::resource(move |task| spawner(ScopedTask { inner: task }), func);
    Resource {
        value: Signal::from_inner(inner.value),
        loading: Signal::from_inner(inner.loading),
    }
}
