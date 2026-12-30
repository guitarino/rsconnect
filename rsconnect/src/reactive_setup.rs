//! Reactive setup: a state factory bundled with scoped mounting.
//!
//! One value carries how to build a piece of reactive state and how to mount
//! it into a scope whose disposal tears the whole graph down. The UI bindings
//! build on this: `rsconnect_freya` ties `mount` to component lifetimes with
//! its provider/consumer hooks, and `rsconnect_gpui` ties it to entity
//! lifetimes with `use_reactive_provider`. Headless code (tests, library internals)
//! can mount directly and dispose explicitly.

use std::rc::Rc;

use crate::scope::{Scope, scoped};

/// A state factory bundled with scoped mounting.
///
/// The factory runs once per [`mount`](Self::mount), inside a fresh scope that
/// owns everything the state is built from: signals, computeds, effects,
/// nested scopes, and resources. Disposing the returned scope stops the state's
/// graph in one call; the UI bindings wire that disposal to component/entity
/// teardown for you.
///
/// # Examples
///
/// ```
/// use rsconnect::ReactiveSetup;
/// use rsconnect_macros::{reactive, reactive_derived};
///
/// #[reactive(counter, counter_derived)]
/// struct Counter {
///     count: i32,
/// }
///
/// #[reactive_derived(counter_derived, counter)]
/// trait CounterDerived {
///     fn doubled(&self) -> i32 {
///         *self.get_count() * 2
///     }
/// }
///
/// fn main() {
///     let setup = ReactiveSetup::new(|| counter::Reactive::new(Counter { count: 0 }));
///     let (mut counter, scope) = setup.mount();
///     assert_eq!(*counter.get_doubled(), 0);
///
///     counter.change_count(|count| *count += 21);
///     assert_eq!(*counter.get_doubled(), 42);
///
///     // Disposing the mount tears down the whole graph the factory built.
///     drop(counter);
///     scope.dispose();
/// }
/// ```
pub struct ReactiveSetup<S: 'static> {
    mounter: Rc<dyn Fn() -> (S, Scope)>,
}

impl<S: 'static> ReactiveSetup<S> {
    /// Bundle a state factory. The factory is called once per
    /// [`mount`](Self::mount); cloning the setup shares the factory, so one
    /// bundle can hand out many independent instances.
    ///
    /// Construction also fixes who owns every mount: samara's `scoped` records
    /// the scope ambient at this call, and each mount creates its scope under
    /// that recorded parent. Build the setup where the state should belong,
    /// normally outside any tracking context (app init, component
    /// construction), where the ambient scope is the root. A setup built
    /// inside a plain [`scope`](crate::scope) hands its mounts to that scope;
    /// one built inside an effect body makes every mount a descendant of the
    /// effect, purged when the effect is disposed.
    ///
    /// The recorded parent belongs to the constructing thread: node keys only
    /// identify nodes in their own thread's graph, so call `mount` on that
    /// thread.
    pub fn new(create: impl Fn() -> S + 'static) -> Self {
        let factory = Rc::new(create);
        let inner = scoped(move |()| factory());
        Self {
            mounter: Rc::new(move || inner(())),
        }
    }

    /// Create the state inside a fresh scope: everything the factory builds
    /// (signals, computeds, effects, nested scopes, resources) is owned by
    /// the returned [`Scope`], and [`Scope::dispose`] tears the state and its
    /// whole graph down.
    ///
    /// The mount scope hangs off the scope recorded at construction, not off
    /// whatever context happens to be executing: mounting inside an effect
    /// body or another scope does not make the state a descendant of it, so
    /// disposing that enclosing context leaves the mounted state alive. The
    /// state ends with the mount scope (or with the state's own drop for
    /// handles like `#[reactive]` structs), never with whatever code happens
    /// to be executing around the mount.
    pub fn mount(&self) -> (S, Scope) {
        (self.mounter)()
    }
}

impl<S: 'static> Clone for ReactiveSetup<S> {
    fn clone(&self) -> Self {
        Self {
            mounter: Rc::clone(&self.mounter),
        }
    }
}

impl<S: 'static> std::fmt::Debug for ReactiveSetup<S> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ReactiveSetup")
            .field("state", &std::any::type_name::<S>())
            .finish_non_exhaustive()
    }
}
