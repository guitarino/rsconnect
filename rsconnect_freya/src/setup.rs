//! Reactive setup for Freya: provider and consumer hooks built on
//! [`ReactiveSetup`].
//!
//! Call [`use_reactive_provider`] in the component that should own a piece of
//! state: you run the setup's factory once per component instance, Freya
//! provides the state to every descendant through context, and unmounting the
//! component disposes its scope. Read it in a descendant with
//! [`use_reactive_state`]. Any tracked rsconnect read in that render
//! subscribes the component, not just the reads inside that call: pull out
//! the state and read individual signals later in the same render and they
//! subscribe too. A write re-renders every subscribed component.
//!
//! Context identifies state by type: one provider per state type per
//! component tree, the same rule Freya's own context follows.

use freya::prelude::{use_drop, use_hook, use_provide_context, use_try_consume};
use rsconnect::ReactiveSetup;

/// Own a [`ReactiveSetup`]'s state in the current component.
///
/// Call it from the component that should own the state, at a fixed position
/// in the component body with a stable call order across renders (the usual
/// rules of hooks). You run the factory once per component instance, and
/// Freya provides the returned state to every descendant through context.
/// Read it there with [`use_reactive_state`] or plain `use_consume`.
/// Unmounting the component disposes its scope: signals, computeds, effects,
/// and resources the factory created stop running and leave the graph.
///
/// The state type must be `Clone` because Freya context stores values by
/// type: `#[reactive]` handles and `Rc`-wrapped state clone cheaply, and every
/// clone points at one live object. Reading the state in the provider's own
/// render body subscribes like any other tracked read there.
///
/// ```rust,no_run
/// use freya::prelude::*;
/// use rsconnect::ReactiveSetup;
/// use rsconnect_freya::use_reactive_provider;
/// use rsconnect_macros::reactive;
///
/// #[reactive(counter)]
/// struct Counter {
///     count: i32,
/// }
///
/// fn app() -> impl IntoElement {
///     let setup = ReactiveSetup::new(|| counter::Reactive::new(Counter { count: 0 }));
///     let _counter = use_reactive_provider(&setup);
///     rect().into_element()
/// }
/// # fn main() {}
/// ```
pub fn use_reactive_provider<S: Clone + 'static>(setup: &ReactiveSetup<S>) -> S {
    // Hook slot 1: run the factory once per component instance. The (state, scope) pair
    // rides in the hook storage for the component's whole life; later renders
    // get a clone of it, cheap for handle-like state.
    let (state, scope) = use_hook(|| setup.mount());
    // Hook slot 2: Freya drops hook values when the component drops, so
    // disposing the scope there tears the state's graph down on unmount.
    use_drop(move || scope.dispose());
    // Hook slot 3: provide a clone to descendants. The stored value is reused
    // on later renders, like every Freya context value.
    use_provide_context(|| state.clone());
    state
}

/// Read a slice of the state provided by [`use_reactive_provider`] above this
/// component.
///
/// The call runs during the component's render, and every tracked rsconnect
/// read in that render subscribes the component to those values through
/// `FREYA_REMOTE`: a write re-renders it. Reads count wherever they happen,
/// not just inside this call. Pull out the state and read individual signals
/// later in the same render body and those reads subscribe too. Skip
/// subscribing with `peek`, `get_untracked`, or reads inside
/// `rsconnect::untrack`, the same way you do everywhere else in the binding.
///
/// The state type cannot be inferred from the call site unless the reader
/// annotates its parameter, so spell it out or annotate the closure:
///
/// ```rust,no_run
/// use freya::prelude::*;
/// use rsconnect_freya::use_reactive_state;
/// use rsconnect_macros::reactive;
///
/// #[reactive(counter)]
/// struct Counter {
///     count: i32,
/// }
///
/// #[derive(PartialEq)]
/// struct CounterLabel;
///
/// impl Component for CounterLabel {
///     fn render(&self) -> impl IntoElement {
///         let count =
///             use_reactive_state::<counter::Reactive, _>(|counter| *counter.get_count());
///         label().text(format!("Count: {count}"))
///     }
/// }
/// # fn main() {}
/// ```
///
/// Panics when no ancestor provided that state type, the same way
/// `use_consume` does.
pub fn use_reactive_state<S: Clone + 'static, T>(read: impl FnOnce(&S) -> T) -> T {
    let state = use_try_consume::<S>().unwrap_or_else(|| {
        panic!(
            "use_reactive_state::<{}> found no provider: call use_reactive_provider \
             for the same state type above this component in the tree",
            std::any::type_name::<S>()
        );
    });
    read(&state)
}
