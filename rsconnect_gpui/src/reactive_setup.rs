//! Provided reactive state shared down a component hierarchy.
//!
//! Call [`use_reactive_provider`] in an ancestor to provide a
//! [`ReactiveSetup`]'s state for the subtree, and read slices of it in a
//! descendant with [`use_reactive_state`]. Reads made inside a render body
//! subscribe the view like every other reactive read in the crate.
//!
//! You provide state through the hierarchy you record with [context](crate::context):
//! embed children as [`ReactiveChild`](crate::ReactiveChild), and read the
//! context docs first if you are new to it.
//!
//! # Examples
//!
//! Call [`use_reactive_provider`] in a panel's constructor to provide a counter,
//! and read the count from a nested label with [`use_reactive_state`]. The
//! label re-renders when the counter changes:
//!
//! ```rust
//! use gpui::{div, prelude::*, Context, Window};
//! use rsconnect::ReactiveSetup;
//! use rsconnect_gpui::{
//!     ReactiveChild, ReactiveRender, ReactiveView, use_reactive_provider, use_reactive_state,
//! };
//! use rsconnect_macros::reactive;
//!
//! #[reactive(counter)]
//! struct Counter {
//!     count: i32,
//! }
//!
//! struct CountLabel;
//!
//! impl ReactiveRender for CountLabel {
//!     fn render(
//!         &mut self,
//!         _window: &mut Window,
//!         cx: &mut Context<ReactiveView<Self>>,
//!     ) -> impl IntoElement {
//!         let count = use_reactive_state(|counter: &counter::Reactive| *counter.get_count(), cx);
//!         div().child(format!("Count: {count}"))
//!     }
//! }
//!
//! struct Panel {
//!     label: ReactiveChild<CountLabel>,
//!     counter: counter::Reactive,
//! }
//!
//! impl ReactiveRender for Panel {
//!     fn render(
//!         &mut self,
//!         _window: &mut Window,
//!         _cx: &mut Context<ReactiveView<Self>>,
//!     ) -> impl IntoElement {
//!         div().child(self.label.clone())
//!     }
//! }
//!
//! fn setup(cx: &mut gpui::App) {
//!     let setup = ReactiveSetup::new(|| counter::Reactive::new(Counter { count: 0 }));
//!     let label = cx.new(|_| ReactiveView::new(CountLabel));
//!     let _panel = cx.new(|cx| {
//!         ReactiveView::new(Panel {
//!             label: ReactiveChild::new(label),
//!             counter: use_reactive_provider(&setup, cx),
//!         })
//!     });
//! }
//! # fn main() {}
//! ```

use crate::context::{lookup_context, use_provide_context};
use gpui::{Context, EntityId};
use rsconnect::{ReactiveSetup, Scope};
use std::any::{Any, TypeId};
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

/// A provided reactive state: the scope owning the state's graph and the
/// state itself, kept so later calls return clones instead of running the
/// factory again.
struct ProvidedState {
    scope: Scope,
    state: Rc<dyn Any>,
}

thread_local! {
    /// One entry per (providing entity, state type): you can provide several
    /// different states on one entity, each with its own slot, and a second
    /// setup whose type is already provided returns clones of the first.
    static PROVIDED_STATES: RefCell<HashMap<(EntityId, TypeId), ProvidedState>> =
        RefCell::new(HashMap::new());
}

/// Dispose every provided state's scope registered for `entity_id`. The
/// context release path calls this; it is idempotent, so it is safe whichever
/// listener runs first.
pub(crate) fn dispose_provided_states(entity_id: EntityId) {
    let stale: Vec<ProvidedState> = PROVIDED_STATES.with(|provided| {
        let mut provided = provided.borrow_mut();
        let keys: Vec<(EntityId, TypeId)> = provided
            .keys()
            .filter(|(id, _)| *id == entity_id)
            .copied()
            .collect();
        keys.into_iter()
            .filter_map(|key| provided.remove(&key))
            .collect()
    });
    for entry in stale {
        entry.scope.dispose();
    }
}

/// Provide a [`ReactiveSetup`]'s state for the current component's subtree.
///
/// The first call for one component and state type runs the setup's factory
/// inside a fresh scope, and every later call for that pair returns a clone
/// of the same state: you run the factory once per (component, type), however
/// many renders the component goes through. You can provide several different
/// state types on one component, each with its own slot, and sharing one
/// setup across components gives each its own instance.
///
/// Build the setup outside the render body, wherever you create the entity.
/// Build it inside a render body and the next render disposes the provided state along
/// with that render's scope.
///
/// Read and write the returned state directly from the component that provided
/// it. Read slices in a descendant with [`use_reactive_state`]. When gpui
/// releases the providing entity, its scope disposes and any handle you
/// cloned into another view stops working.
///
/// ```rust
/// use gpui::{Context, Window, div, prelude::*};
/// use rsconnect::ReactiveSetup;
/// use rsconnect_gpui::{ReactiveRender, ReactiveView, use_reactive_provider};
/// use rsconnect_macros::reactive;
///
/// #[reactive(counter)]
/// struct Counter {
///     count: i32,
/// }
///
/// struct Panel {
///     setup: ReactiveSetup<counter::Reactive>,
/// }
///
/// impl ReactiveRender for Panel {
///     fn render(
///         &mut self,
///         _window: &mut Window,
///         cx: &mut Context<ReactiveView<Self>>,
///     ) -> impl IntoElement {
///         let counter = use_reactive_provider(&self.setup, cx);
///         div().child(format!("Count: {}", *counter.get_count()))
///     }
/// }
/// # fn main() {}
/// ```
///
/// The state type must be `Clone`. `#[reactive]` handles clone as
/// reference-count increments.
pub fn use_reactive_provider<S: Clone + 'static, V: 'static>(
    setup: &ReactiveSetup<S>,
    cx: &Context<V>,
) -> S {
    let entity_id = cx.entity_id();
    let state_type = TypeId::of::<S>();

    // Already provided for this component under this type: hand out a clone.
    if let Some(state) = PROVIDED_STATES.with(|provided| {
        provided
            .borrow()
            .get(&(entity_id, state_type))
            .and_then(|entry| entry.state.downcast_ref::<S>().cloned())
    }) {
        return state;
    }

    let (state, scope) = setup.mount();
    use_provide_context(state.clone(), cx);
    PROVIDED_STATES.with(|provided| {
        provided.borrow_mut().insert(
            (entity_id, state_type),
            ProvidedState {
                scope,
                state: Rc::new(state.clone()),
            },
        );
    });
    state
}

/// Read a slice of the reactive state provided above this component with
/// [`use_reactive_provider`].
///
/// The call runs during the component's render, and every tracked rsconnect
/// read in that render subscribes the view: a write re-renders it. Reads
/// count wherever they happen, not just inside this call. Pull out the state
/// and read individual signals later in the same render body and those reads
/// subscribe too. Skip subscribing with `peek`, `get_untracked`, or reads
/// inside `rsconnect::untrack`, the same way you do everywhere else in the
/// crate.
///
/// Panics when no ancestor provided the state type. If you provided the state,
/// read it directly: you hold what [`use_reactive_provider`] returned.
///
/// ```rust
/// use gpui::{Context, Window, div, prelude::*};
/// use rsconnect_gpui::{ReactiveRender, ReactiveView, use_reactive_state};
/// use rsconnect_macros::reactive;
///
/// #[reactive(counter)]
/// struct Counter {
///     count: i32,
/// }
///
/// struct Label;
///
/// impl ReactiveRender for Label {
///     fn render(
///         &mut self,
///         _window: &mut Window,
///         cx: &mut Context<ReactiveView<Self>>,
///     ) -> impl IntoElement {
///         let count =
///             use_reactive_state(|counter: &counter::Reactive| *counter.get_count(), cx);
///         div().child(format!("Count: {count}"))
///     }
/// }
/// # fn main() {}
/// ```
pub fn use_reactive_state<S: Clone + 'static, T, V: 'static>(
    read: impl FnOnce(&S) -> T,
    cx: &Context<V>,
) -> T {
    let state = lookup_context::<S>(cx.entity_id()).unwrap_or_else(|| {
        panic!(
            "use_reactive_state::<{}> found no ancestor providing it: call \
             use_reactive_provider for the same state type in an ancestor \
             component, and embed this component in that ancestor's render \
             body as a ReactiveChild (or connect the hierarchy with \
             link_component)",
            std::any::type_name::<S>()
        )
    });
    read(&state)
}
