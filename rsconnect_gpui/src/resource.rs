//! Driving rsconnect async resources from gpui's executor.
//!
//! [`rsconnect::resource`] re-fetches whenever signals read inside its fetch
//! closure change, and hands each fetch future to a spawner you provide. In a
//! gpui app the natural spawner is gpui's foreground executor, which drives
//! non-`Send` futures on the main thread, where the reactive graph lives.
//! [`gpui_resource`] wires that up in one call.
//!
//! The resource's `value` and `loading` fields are ordinary signals, so reading
//! them inside a [`ReactiveRender`](crate::view::ReactiveRender)'s render body
//! re-renders the view as results arrive:
//!
//! ```no_run
//! use gpui::{Context, ForegroundExecutor, Window};
//! use rsconnect_gpui::gpui_resource;
//!
//! struct UserCard {
//!     user_id: rsconnect::Signal<u32>,
//!     user: rsconnect::Resource<String>,
//! }
//!
//! impl UserCard {
//!     fn new(executor: &ForegroundExecutor) -> Self {
//!         let user_id = rsconnect::signal(1);
//!         let user = gpui_resource(executor, {
//!             let user_id = user_id.clone();
//!             move || {
//!                 let id = user_id.get(); // tracked: a dependency of the resource
//!                 async move { fetch_user(id).await }
//!             }
//!         });
//!         Self { user_id, user }
//!     }
//! }
//! # async fn fetch_user(id: u32) -> String { format!("user{id}") }
//! ```
//!
//! # Lifetime
//!
//! A resource cancels its in-flight fetch when its rsconnect scope is disposed.
//! Created at the top level of a view constructor, its scope is the root scope,
//! so it outlives the view unless you tie it down yourself. The two comfortable
//! patterns:
//!
//! - Hold the resource inside a `#[reactive]` struct field: the struct's scope
//!   is disposed when the last handle drops, cancelling the resource with it.
//! - Create the resource inside an explicit [`rsconnect::scope`] held by the
//!   view, and dispose that scope from a
//!   [`Context::on_release`](gpui::Context::on_release) callback registered in
//!   the view constructor.

use gpui::ForegroundExecutor;
use rsconnect::{Resource, ScopedTask, resource};
use std::future::Future;

/// A spawner that drives rsconnect fetch tasks on gpui's foreground executor.
///
/// rsconnect fetch tasks are `!Send` futures bound to the resource's scope; the
/// foreground executor runs them on the main thread, where the reactive graph
/// lives. Pass the result to [`rsconnect::resource`] directly when you want the
/// raw API, or use [`gpui_resource`], which does it for you.
pub fn gpui_spawner(executor: &ForegroundExecutor) -> impl Fn(ScopedTask) + 'static {
    let executor = executor.clone();
    move |task: ScopedTask| {
        executor.spawn(task).detach();
    }
}

/// [`rsconnect::resource`] wired to gpui's foreground executor.
///
/// The fetch closure runs synchronously on every (re)fetch; the signals it
/// reads become dependencies, and a dependency change cancels the in-flight
/// future and refetches. See [`rsconnect::resource`] for the full semantics.
/// Errors are not modeled: make the output a `Result` when a fetch can fail.
pub fn gpui_resource<T, F, Fut>(executor: &ForegroundExecutor, fetch: F) -> Resource<T>
where
    F: Fn() -> Fut + 'static,
    Fut: Future<Output = T> + 'static,
    T: 'static,
{
    resource(gpui_spawner(executor), fetch)
}
