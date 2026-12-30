//! The reactive view wrapper: [`ReactiveRender`] and [`ReactiveView`].
//!
//! Implement [`ReactiveRender`] on your view type and the whole render body is
//! reactive automatically: every signal, computed, or reactive-struct read
//! inside it subscribes the view, and the view redraws when those values
//! change. You write no tracking call and no `cx.notify()`.
//!
//! Wrap the view in [`ReactiveView`] to make it a gpui entity: the wrapper
//! renders your view with a tracking context around every
//! [`ReactiveRender::render`] call, and derefs to your view type, so listener
//! callbacks (`this` is a `&mut ReactiveView<V>`) and `handle.read` results
//! reach your fields directly.
//!
//! # Examples
//!
//! Implement [`ReactiveRender`], hold your state in a `#[reactive]` struct,
//! and create the entity with [`ReactiveView::new`] where you would create
//! any gpui view:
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
//!                         // The write alone re-renders the view; field access
//!                         // resolves through Deref.
//!                         this.counter.change_count(|count| *count += 1);
//!                     })),
//!             )
//!     }
//! }
//!
//! fn setup(cx: &mut gpui::App) {
//!     let _counter = cx.new(|_| ReactiveView::new(CounterView {
//!         counter: counter::Reactive::new(Counter { count: 0 }),
//!     }));
//! }
//! # fn main() {}
//! ```
//!
//! # Opting out of tracking
//!
//! - **Per read:** wrap reads in [`rsconnect::untrack`] (or use
//!   `get_untracked`) so they do not subscribe the view.
//! - **Per effect:** create a nested [`rsconnect::effect`] inside the body for
//!   reactive side effects; its dependencies re-run it without re-rendering
//!   the view. When such an effect *writes* a signal it also reads (e.g.
//!   incrementing a counter it displays), wrap the write in
//!   [`rsconnect::untrack`] so the read inside `update` cannot subscribe the
//!   effect to its own target, which would re-trigger it in a loop.
//! - **Per view:** implement gpui's [`Render`] directly (without
//!   [`ReactiveRender`]) for a view with no reactive binding at all.

use gpui::{Context, IntoElement, Render, Window};

/// The gpui entity for a reactive view. Create it with [`ReactiveView::new`]
/// and hand the resulting `Entity<ReactiveView<V>>` to gpui like any other
/// view. [`Deref`](std::ops::Deref) and [`DerefMut`](std::ops::DerefMut) to
/// the inner view, so field access through the wrapper (listener callbacks,
/// `handle.read` results) works directly.
pub struct ReactiveView<V>(V);

impl<V> ReactiveView<V> {
    /// Wrap a view value into its reactive gpui entity payload.
    pub fn new(view: V) -> Self {
        ReactiveView(view)
    }
}

impl<V> std::ops::Deref for ReactiveView<V> {
    type Target = V;
    fn deref(&self) -> &V {
        &self.0
    }
}

impl<V> std::ops::DerefMut for ReactiveView<V> {
    fn deref_mut(&mut self) -> &mut V {
        &mut self.0
    }
}

/// Implement this on a view type to make its entire render body reactive.
///
/// The method mirrors gpui's [`Render::render`]: same parameters and element
/// return, with the context typed for the [`ReactiveView`] wrapper that owns
/// the entity. Every reactive read inside subscribes the view, and the view
/// redraws when those values change.
///
/// The bounds match gpui's own `Render: 'static + Sized`: `Sized` is needed
/// for `Context<ReactiveView<Self>>` to be well-formed, `'static` for the
/// entity.
///
/// See the [module docs] for opt-outs.
///
/// [module docs]: crate::view
pub trait ReactiveRender: 'static + Sized {
    /// The view's render body, tracked automatically.
    fn render(
        &mut self,
        window: &mut Window,
        cx: &mut Context<ReactiveView<Self>>,
    ) -> impl IntoElement;
}

/// The blanket `Render` impl: this crate owns `ReactiveView<V>`, so the orphan
/// rule allows implementing gpui's foreign `Render` for it, and the tracking
/// wrapper is written once, here, for every reactive view.
impl<V: ReactiveRender + 'static> Render for ReactiveView<V> {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // Enter the binding's tracking context for the duration of the body:
        // every reactive read inside subscribes this entity, and the binding
        // notifies it when those values change (see the crate-internal
        // `binding` module).
        let effect = crate::binding::binding_for(cx, cx.entity_id());
        let _guard = effect.enter_context();
        // Publish this component as the one rendering: a [`ReactiveChild`]
        // embedded in the body records its hierarchy edge against this
        // entity while the body runs.
        let _published = crate::context::publish_current_component(cx);
        // Qualified call: a view type that also implements gpui's `Render`
        // would otherwise make `self.0.render(...)` ambiguous.
        ReactiveRender::render(&mut self.0, window, cx)
    }
}
