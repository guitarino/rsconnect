//! Provided reactive state shared down a view hierarchy.
//!
//! Call [`use_reactive_provider`] once where the providing view is
//! constructed to mount a [`ReactiveSetup`]'s state and provide it for the
//! current scope's subtree, and read slices of it in descendants with
//! [`use_reactive_state`]. Reads made inside a view body or effect subscribe
//! like every other reactive read in the crate: a write re-renders the views
//! that read the value.
//!
//! In an app, the provider runs where the providing view is built and the
//! consumer in the consuming view's body; floem resolves both against the
//! scope being rendered. The examples here use bare scopes so they run
//! headless.
//!
//! # Examples
//!
//! ```
//! use floem_reactive::Scope;
//! use rsconnect::ReactiveSetup;
//! use rsconnect_floem::{use_reactive_provider, use_reactive_state};
//! use rsconnect_macros::reactive;
//!
//! #[reactive(counter)]
//! struct Counter {
//!     count: i32,
//! }
//!
//! fn main() {
//!     let setup = ReactiveSetup::new(|| counter::Reactive::new(Counter { count: 0 }));
//!
//!     let parent = Scope::new();
//!     parent.enter(|| {
//!         // The provider runs the factory once and provides the state for
//!         // this scope's subtree.
//!         let mut counter = use_reactive_provider(&setup);
//!
//!         let child = parent.create_child();
//!         child.enter(|| {
//!             let count = use_reactive_state(|counter: &counter::Reactive| *counter.get_count());
//!             assert_eq!(count, 0);
//!         });
//!
//!         counter.change_count(|count| *count += 5);
//!
//!         // The same consumer now reads the updated value.
//!         child.enter(|| {
//!             let count = use_reactive_state(|counter: &counter::Reactive| *counter.get_count());
//!             assert_eq!(count, 5);
//!         });
//!     });
//!
//!     // Disposing the scope drops the holder signal, which disposes the
//!     // mount's whole graph.
//!     parent.dispose();
//! }
//! ```

use std::{
    any::{Any, TypeId},
    cell::RefCell,
    rc::Rc,
};

use floem_reactive::{Context, Scope};
use rsconnect::{ReactiveSetup, Scope as RsScope};

/// One live provide: the floem scope that provided the state, the state's
/// type, and a cached clone of the handle so repeated provider calls in the
/// same scope hand out the same instance.
struct Provided {
    provider_scope: Scope,
    type_id: TypeId,
    state: Rc<dyn Any>,
}

thread_local! {
    /// Every live provide, one entry per (providing scope, state type). The
    /// holder signal's `Drop` removes its entry when the scope dies, so
    /// entries never outlive the scope they belong to.
    static PROVIDED: RefCell<Vec<Provided>> = const { RefCell::new(Vec::new()) };
}

/// The value of the holder signal: the mount's rsconnect scope, plus enough
/// to find and remove the cache entry. Nobody reads or writes the signal; it
/// exists purely to tie the graph's lifetime to the floem scope's.
struct Mount {
    scope: RsScope,
    provider_scope: Scope,
    type_id: TypeId,
}

impl Drop for Mount {
    fn drop(&mut self) {
        // Both steps touch thread-locals that may already be destroyed at
        // thread exit, and disposal can re-enter user cleanup: remove the
        // cache entry first, then tear the graph down.
        let _ = PROVIDED.try_with(|provided| {
            provided.borrow_mut().retain(|entry| {
                !(entry.provider_scope == self.provider_scope && entry.type_id == self.type_id)
            });
        });
        self.scope.dispose();
    }
}

/// Provide a [`ReactiveSetup`]'s state for the current scope's subtree.
///
/// The first call for one scope and state type runs the setup's factory
/// inside a fresh rsconnect scope; every later call for the same pair returns
/// a clone of the same state, so view re-renders never remount. You can
/// provide several different state types from one scope, each with its own
/// slot, and sharing one setup across scopes gives each its own instance.
///
/// Build the setup wherever you create the view tree; building it inside a
/// view body makes every mount a descendant of the scope recorded at
/// construction, which is usually not what you want.
///
/// Read and write the returned state directly from the providing view. Read
/// slices in a descendant with [`use_reactive_state`]. When the providing
/// scope is disposed — a view or window going away — the holder signal drops
/// and the state's whole graph goes with it; handles you cloned elsewhere
/// stop working.
///
/// # Examples
///
/// ```
/// use floem_reactive::Scope;
/// use rsconnect::ReactiveSetup;
/// use rsconnect_floem::use_reactive_provider;
/// use rsconnect_macros::reactive;
///
/// #[reactive(counter)]
/// struct Counter {
///     count: i32,
/// }
///
/// fn main() {
///     let setup = ReactiveSetup::new(|| counter::Reactive::new(Counter { count: 0 }));
///     let scope = Scope::new();
///     scope.enter(|| {
///         let mut counter = use_reactive_provider(&setup);
///         counter.change_count(|count| *count += 1);
///         assert_eq!(*counter.get_count(), 1);
///
///         // A second call in the same scope returns the same instance.
///         let again = use_reactive_provider(&setup);
///         assert_eq!(*again.get_count(), 1);
///     });
///
///     // Disposing the scope drops the holder signal, which disposes the
///     // mount's whole graph.
///     scope.dispose();
/// }
/// ```
pub fn use_reactive_provider<S: Clone + 'static>(setup: &ReactiveSetup<S>) -> S {
    let provider_scope = Scope::current();
    let type_id = TypeId::of::<S>();

    // Already provided for this scope under this type: hand out the clone.
    if let Some(state) = PROVIDED
        .try_with(|provided| {
            provided
                .borrow()
                .iter()
                .find(|entry| entry.provider_scope == provider_scope && entry.type_id == type_id)
                .and_then(|entry| entry.state.downcast_ref::<S>().cloned())
        })
        .unwrap_or(None)
    {
        return state;
    }

    let (state, rs_scope) = setup.mount();

    // The holder lives in the providing floem scope: disposing the scope
    // drops it, and its Drop disposes the rsconnect graph and removes the
    // cache entry.
    let _holder = provider_scope.create_signal(Mount {
        scope: rs_scope,
        provider_scope,
        type_id,
    });

    // Descendants find the state by walking up the scope tree.
    Context::provide(state.clone());

    let _ = PROVIDED.try_with(|provided| {
        provided.borrow_mut().push(Provided {
            provider_scope,
            type_id,
            state: Rc::new(state.clone()),
        });
    });

    state
}

/// Read a slice of the reactive state provided above the current view with
/// [`use_reactive_provider`].
///
/// The call runs during the view's body, and every tracked rsconnect read
/// inside subscribes the view: a write re-renders it. Reads count wherever
/// they happen, not just inside this call — pull the state out of the
/// closure and read individual signals later in the same body and those
/// reads subscribe too. Skip subscribing with `peek`, `get_untracked`, or
/// reads inside `rsconnect::untrack`, the same way you do everywhere else in
/// the crate.
///
/// Panics when no ancestor provided the state type. If you provided the
/// state, read it directly: you hold what [`use_reactive_provider`] returned.
///
/// # Examples
///
/// ```
/// use floem_reactive::Scope;
/// use rsconnect::ReactiveSetup;
/// use rsconnect_floem::{use_reactive_provider, use_reactive_state};
/// use rsconnect_macros::reactive;
///
/// #[reactive(counter)]
/// struct Counter {
///     count: i32,
/// }
///
/// fn main() {
///     let setup = ReactiveSetup::new(|| counter::Reactive::new(Counter { count: 0 }));
///     let parent = Scope::new();
///     parent.enter(|| {
///         let mut counter = use_reactive_provider(&setup);
///
///         let child = parent.create_child();
///         child.enter(|| {
///             let count = use_reactive_state(|counter: &counter::Reactive| *counter.get_count());
///             assert_eq!(count, 0);
///         });
///
///         counter.change_count(|count| *count += 2);
///
///         child.enter(|| {
///             let count = use_reactive_state(|counter: &counter::Reactive| *counter.get_count());
///             assert_eq!(count, 2);
///         });
///     });
///
///     parent.dispose();
/// }
/// ```
pub fn use_reactive_state<S: Clone + 'static, T>(read: impl FnOnce(&S) -> T) -> T {
    let state = Context::get::<S>().unwrap_or_else(|| {
        panic!(
            "use_reactive_state::<{}> found no ancestor providing it: call \
             use_reactive_provider for the same state type in an ancestor view, \
             and build this view inside that ancestor's subtree",
            std::any::type_name::<S>()
        )
    });
    read(&state)
}
#[cfg(test)]
mod tests {
    use std::{cell::Cell, rc::Rc};

    use floem_reactive::{Effect, Scope};
    use rsconnect_macros::reactive;

    use super::{use_reactive_provider, use_reactive_state};
    use crate::FLOEM_REMOTE;
    use rsconnect::ReactiveSetup;

    #[reactive(counter)]
    struct Counter {
        count: i32,
    }

    #[reactive(labeled)]
    struct Labeled {
        label: String,
    }

    #[test]
    fn provide_consume_roundtrip() {
        let setup = ReactiveSetup::new(|| counter::Reactive::new(Counter { count: 0 }));
        let parent = Scope::new();
        parent.enter(|| {
            let mut counter = use_reactive_provider(&setup);

            let child = parent.create_child();
            child.enter(|| {
                let count = use_reactive_state(|counter: &counter::Reactive| *counter.get_count());
                assert_eq!(count, 0);
            });

            counter.change_count(|count| *count += 5);

            child.enter(|| {
                let count = use_reactive_state(|counter: &counter::Reactive| *counter.get_count());
                assert_eq!(count, 5);
            });
        });
        parent.dispose();
    }

    #[test]
    fn provider_runs_the_factory_once_per_scope_and_type() {
        let runs = Rc::new(Cell::new(0usize));
        let runs2 = runs.clone();
        let setup = ReactiveSetup::new(move || {
            runs2.set(runs2.get() + 1);
            counter::Reactive::new(Counter { count: 0 })
        });

        let scope = Scope::new();
        scope.enter(|| {
            let mut first = use_reactive_provider(&setup);
            let second = use_reactive_provider(&setup);
            assert_eq!(runs.get(), 1);

            // Same instance: a write through one is visible through the other.
            first.change_count(|count| *count = 9);
            assert_eq!(*second.get_count(), 9);
        });
        scope.dispose();
    }

    #[test]
    fn nested_provider_shadows_the_ancestors() {
        let setup = ReactiveSetup::new(|| counter::Reactive::new(Counter { count: 0 }));
        let parent = Scope::new();
        parent.enter(|| {
            let mut outer = use_reactive_provider(&setup);
            outer.change_count(|count| *count = 1);

            let child = parent.create_child();
            child.enter(|| {
                let mut inner = use_reactive_provider(&setup);
                inner.change_count(|count| *count = 2);

                let grandchild = child.create_child();
                grandchild.enter(|| {
                    let count =
                        use_reactive_state(|counter: &counter::Reactive| *counter.get_count());
                    assert_eq!(count, 2);
                });
            });

            // The ancestor still sees its own state.
            assert_eq!(*outer.get_count(), 1);
        });
        parent.dispose();
    }

    #[test]
    fn disposal_on_scope_dispose_tears_down_the_graph() {
        rsconnect::add_remote(FLOEM_REMOTE);
        let setup = ReactiveSetup::new(|| counter::Reactive::new(Counter { count: 0 }));
        let scope = Scope::new();
        scope.enter(|| {
            let _counter = use_reactive_provider(&setup);
            assert_eq!(crate::MIRRORS.with(|mirrors| mirrors.borrow().len()), 1);
        });

        scope.dispose();

        assert_eq!(crate::MIRRORS.with(|mirrors| mirrors.borrow().len()), 0);
        rsconnect::remove_remote(FLOEM_REMOTE);
    }

    #[test]
    fn cache_entry_removed_after_dispose_allows_a_fresh_mount() {
        let runs = Rc::new(Cell::new(0usize));
        let runs2 = runs.clone();
        let setup = ReactiveSetup::new(move || {
            runs2.set(runs2.get() + 1);
            counter::Reactive::new(Counter { count: 0 })
        });

        let first = Scope::new();
        first.enter(|| {
            let _counter = use_reactive_provider(&setup);
        });
        first.dispose();

        let second = Scope::new();
        second.enter(|| {
            let _counter = use_reactive_provider(&setup);
            // A fresh mount, not a stale cache hit.
            assert_eq!(runs.get(), 2);
        });
        second.dispose();
    }

    #[test]
    fn several_types_share_one_scope() {
        let counter_setup = ReactiveSetup::new(|| counter::Reactive::new(Counter { count: 0 }));
        let labeled_setup = ReactiveSetup::new(|| {
            labeled::Reactive::new(Labeled {
                label: String::from("seed"),
            })
        });

        let scope = Scope::new();
        scope.enter(|| {
            let mut counter = use_reactive_provider(&counter_setup);
            let mut labeled = use_reactive_provider(&labeled_setup);

            counter.change_count(|count| *count += 3);
            labeled.change_label(|label| *label = String::from("updated"));

            let count = use_reactive_state(|counter: &counter::Reactive| *counter.get_count());
            assert_eq!(count, 3);
            let label =
                use_reactive_state(|labeled: &labeled::Reactive| labeled.get_label().clone());
            assert_eq!(label, "updated");
        });
        scope.dispose();
    }

    #[test]
    fn consumed_reads_subscribe_effects() {
        rsconnect::add_remote(FLOEM_REMOTE);
        let setup = ReactiveSetup::new(|| counter::Reactive::new(Counter { count: 0 }));
        let seen = Rc::new(std::cell::RefCell::new(Vec::new()));
        let scope = Scope::new();
        scope.enter(|| {
            let mut counter = use_reactive_provider(&setup);
            Effect::new({
                let log = seen.clone();
                move |_| {
                    let count =
                        use_reactive_state(|counter: &counter::Reactive| *counter.get_count());
                    log.borrow_mut().push(count);
                }
            });

            counter.change_count(|count| *count += 1);
        });
        scope.dispose();
        rsconnect::remove_remote(FLOEM_REMOTE);
        assert_eq!(*seen.borrow(), vec![0, 1]);
    }

    #[test]
    fn use_reactive_state_panics_without_a_provider() {
        let scope = Scope::new();
        let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            scope.enter(|| {
                use_reactive_state::<counter::Reactive, _>(|_| 0);
            });
        }));
        assert!(outcome.is_err());
    }
}
