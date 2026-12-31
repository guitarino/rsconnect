//! # rsconnect_gpui
//!
//! GPUI bindings for [`rsconnect`](https://github.com/guitarino/rsconnect/tree/main/README.md)'s signals-based reactive state: implement
//! [`ReactiveRender`] on your view type, and every signal, computed, or
//! reactive-struct read inside its render body subscribes the view. When those
//! values change, the view redraws itself; you write no `cx.notify()` call and
//! no subscription bookkeeping.
//!
//! ```rust
//! use gpui::{div, prelude::*, Context, Window};
//! use rsconnect_gpui::{ReactiveRender, ReactiveView};
//! use rsconnect_macros::reactive;
//!
//! #[reactive(counter)]
//! struct Counter {
//!     count: i32,
//! }
//!
//! struct CounterView {
//!     counter: counter::Reactive,
//! }
//!
//! impl ReactiveRender for CounterView {
//!     fn render(
//!         &mut self,
//!         _window: &mut Window,
//!         cx: &mut Context<ReactiveView<Self>>,
//!     ) -> impl IntoElement {
//!         div()
//!             .child(format!("Count: {}", *self.counter.get_count()))
//!             .child(
//!                 div()
//!                     .id("increment")
//!                     .child("Increment")
//!                     .on_click(cx.listener(|this, _, _, _| {
//!                         // The write alone re-renders the view.
//!                         this.counter.change_count(|count| *count += 1);
//!                     })),
//!             )
//!     }
//! }
//! # fn main() {}
//! ```
//!
//! Dependencies are re-collected on every render: a branch that stops reading a
//! value stops depending on it, so conditional UI subscribes to exactly what it
//! displays. The tracking binding is created on the view's first render and
//! disposed when the entity is released, so the reactive graph returns to its
//! baseline when views die.
//!
//! ## State patterns
//!
//! `rsconnect` state composes with gpui ownership the way you would expect.
//! Reactive-struct handles are cheap `Rc` clones and own their graph scopes:
//!
//! - **View-local state:** signals or a `#[reactive]` struct as view fields.
//!   A `#[reactive]` struct disposes its scope when the last handle drops, so
//!   view-local state cleans up with the view. Raw signals created in a
//!   constructor belong to the root scope; providing one with
//!   [`use_reactive_provider`] at construction puts it in a scope disposed
//!   when the entity is released.
//! - **State shared across views:** create one `#[reactive]` object and clone
//!   its handle into every view that renders it. Cloning is a reference-count
//!   increment; all clones point at one live object, and every view that reads
//!   it in its render body redraws when the value changes.
//! - **Component context:** embed children as [`ReactiveChild`] to record
//!   their hierarchy edges while the parent renders. Provide a plain value
//!   with [`use_provide_context`] and read it in a descendant with
//!   [`use_consume`] or [`use_try_consume`].
//! - **Provided reactive state:** call [`use_reactive_provider`] in an
//!   ancestor to provide a [`rsconnect::ReactiveSetup`]'s state for the
//!   subtree. Read it in a descendant with [`use_reactive_state`]. Any
//!   tracked rsconnect read in that render subscribes the view, not just the
//!   reads inside the call.
//! - **Window-scoped state:** hold the reactive object in the window's root
//!   view; it lives and dies with the window.
//! - **App-wide state:** a gpui [`Global`](gpui::Global) holding a reactive
//!   handle works because both systems are single-threaded; reads inside
//!   render bodies subscribe normally.
//! - **Async state:** [`gpui_resource`] drives an [`rsconnect::resource`] from
//!   gpui's foreground executor; its `value`/`loading` signals re-render views
//!   as results arrive.
//!
//! A complete view over a macro-generated reactive struct, derived value and
//! all:
//!
//! ```rust
//! use gpui::{div, prelude::*, Context, Window};
//! use rsconnect_gpui::{ReactiveRender, ReactiveView};
//! use rsconnect_macros::{reactive, reactive_derived};
//!
//! #[reactive(profile, profile_derived)]
//! struct Profile {
//!     first_name: String,
//!     last_name: String,
//! }
//!
//! #[reactive_derived(profile_derived, profile)]
//! trait ProfileDerived {
//!     fn full_name(&self) -> String {
//!         format!("{} {}", *self.get_first_name(), *self.get_last_name())
//!     }
//! }
//!
//! struct ProfileView {
//!     profile: profile::Reactive,
//! }
//!
//! impl ReactiveRender for ProfileView {
//!     fn render(
//!         &mut self,
//!         _window: &mut Window,
//!         cx: &mut Context<ReactiveView<Self>>,
//!     ) -> impl IntoElement {
//!         div()
//!             .child(format!("Name: {}", *self.profile.get_full_name()))
//!             .child(
//!                 div()
//!                     .id("rename")
//!                     .child("Rename")
//!                     .on_click(cx.listener(|this, _, _, _| {
//!                         // The derived value recomputes and this view redraws.
//!                         this.profile.change_first_name(|name| *name = "Ada".to_string());
//!                     })),
//!             )
//!     }
//! }
//!
//! # fn main() {
//! let _view = ProfileView {
//!     profile: profile::Reactive::new(Profile {
//!         first_name: "Ada".to_string(),
//!         last_name: "Lovelace".to_string(),
//!     }),
//! };
//! # }
//! ```
//!
//! ## Opting out of tracking
//!
//! - **Per read:** [`rsconnect::untrack`] (or `get_untracked`) around reads that
//!   should not subscribe the view, including increments performed from inside
//!   a reactive context that also reads the target signal, which would otherwise
//!   re-trigger in a loop.
//! - **Per effect:** create a nested [`rsconnect::effect`] inside the render body
//!   for side effects; its dependencies re-run it without re-rendering the view.
//! - **Per view:** implement gpui's `Render` directly (skipping [`ReactiveRender`])
//!   for a view with no reactive binding at all.
//!
//! ## Notifications and batching
//!
//! A write notifies its dependents right away. When the write happens inside a
//! gpui dispatch, such as a click handler, the redraw is handed to gpui's
//! foreground executor and lands on the next frame; changes arriving before
//! then coalesce into that one redraw. Wrap a handler that writes several
//! values in [`rsconnect::run_action`] and the view redraws once against one
//! consistent state.
//!
//! ## Threading
//!
//! rsconnect graphs and gpui apps are both single-threaded and share one
//! thread, so everything happens on the gpui main thread, where
//! `Render::render` runs anyway. rsconnect state cannot cross threads; see the
//! `rsconnect` README for the snapshot-and-sync pattern when you genuinely need
//! multiple threads.

#![deny(missing_docs)]

mod binding;
mod context;
mod reactive_setup;
pub mod resource;
pub mod view;

pub use context::{
    ReactiveChild, link_component, use_consume, use_provide_context, use_try_consume,
};
pub use reactive_setup::{use_reactive_provider, use_reactive_state};
pub use resource::{gpui_resource, gpui_spawner};
pub use view::{ReactiveRender, ReactiveView};
