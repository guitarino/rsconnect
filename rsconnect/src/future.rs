//! Async resources and the single-threaded executor.
//!
//! Wraps `samara_signals::{Resource, join, poll, resource, spawn}`.

use crate::signal::Signal;

/// A reactive async value: re-fetches whenever signals read inside the
/// fetch closure change.
///
/// The closure runs synchronously on every (re)fetch — signal reads inside
/// it are tracked, so they become the resource's dependencies. The returned
/// future is spawned on the local executor; when a dependency changes
/// again, the effect re-runs and the in-flight future is aborted, so a
/// stale result is never written.
///
/// While re-fetching, `value` keeps the previous result and `loading` is
/// `true`. Errors are not modeled — make `Output` a `Result` if needed.
pub struct Resource<T> {
    pub value: Signal<Option<T>>,
    pub loading: Signal<bool>,
}

/// Spawn an async task on the single-threaded executor.
pub fn spawn<F>(future: F)
where
    F: std::future::Future<Output = ()> + 'static,
{
    crate::dispose::note_thread_usage();
    samara_signals::spawn(future);
}

/// Run all pending async tasks.
pub async fn join() {
    samara_signals::join().await
}

/// Poll the executor once for pending tasks.
pub async fn poll() {
    samara_signals::poll().await
}

/// Create a [`Resource`] that re-fetches whenever signals read in `func`
/// change.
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
