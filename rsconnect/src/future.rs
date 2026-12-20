//! Async resources and the single-threaded executor.
//!
//! Wraps `samara_signals::{Resource, join, poll, resource, spawn}`.

use crate::signal::Signal;

/// A reactive async value: re-fetches whenever signals read inside the
/// fetch closure change.
///
/// The closure runs synchronously on every (re)fetch, and the signal reads
/// inside it are tracked, so they become the resource's dependencies. The
/// returned future is spawned on the local executor; when a dependency
/// changes again, the effect re-runs and the in-flight future is aborted, so
/// a stale result is never written.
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

/// Spawn an async task on the thread-local, single-threaded executor. The
/// task's output must be `()`.
///
/// Wraps [`samara_signals::spawn`](https://github.com/wuzekang/samara).
pub fn spawn<F>(future: F)
where
    F: std::future::Future<Output = ()> + 'static,
{
    crate::dispose::note_thread_usage();
    samara_signals::spawn(future);
}

/// Run all pending async tasks on the thread-local executor. Drive it from
/// any runtime that can run local futures.
///
/// Wraps [`samara_signals::join`](https://github.com/wuzekang/samara).
pub async fn join() {
    samara_signals::join().await
}

/// Poll the thread-local executor once for pending tasks.
///
/// Wraps [`samara_signals::poll`](https://github.com/wuzekang/samara).
pub async fn poll() {
    samara_signals::poll().await
}

/// Create a [`Resource`] that re-fetches whenever signals read in `func`
/// change. The closure runs synchronously on every (re)fetch; the signals it
/// reads become dependencies. A dependency change aborts the in-flight
/// future and refetches, so a stale result is never written.
///
/// Wraps [`samara_signals::resource`](https://github.com/wuzekang/samara).
///
/// # Examples
///
/// ```
/// use rsconnect::{join, resource, signal};
///
/// let user_id = signal(1);
///
/// let user = resource(move || {
///     let id = user_id.get(); // tracked: becomes a dependency
///     async move { format!("user{id}") }
/// });
///
/// futures::executor::block_on(join());
/// assert_eq!(user.value.get(), Some("user1".to_string()));
///
/// user_id.set(2); // triggers a refetch
/// futures::executor::block_on(join());
/// assert_eq!(user.value.get(), Some("user2".to_string()));
/// ```
pub fn resource<Func, Fut, Output>(func: Func) -> Resource<Output>
where
    Func: Fn() -> Fut + 'static,
    Fut: std::future::Future<Output = Output> + 'static,
    Output: 'static,
{
    crate::dispose::note_thread_usage();
    let inner = samara_signals::resource(func);
    Resource {
        value: Signal::from_inner(inner.value),
        loading: Signal::from_inner(inner.loading),
    }
}
