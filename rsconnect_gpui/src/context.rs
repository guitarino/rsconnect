//! Component context: share values down a component hierarchy.
//!
//! gpui does not track which view renders inside which, so record the
//! hierarchy yourself: embed each child as a [`ReactiveChild`] in the parent's
//! render body. The edge exists before the child renders, so you can read
//! context from that descendant on its first frame. Provide a value to the
//! subtree with [`use_provide_context`], and read the nearest provided value
//! of a type in a descendant with [`use_consume`] or [`use_try_consume`].
//! Reads made inside a render body subscribe the view like every other
//! reactive read in the crate.
//!
//! Read [`reactive_setup`](crate::reactive_setup) after this one: you provide
//! reactive state ([`rsconnect::ReactiveSetup`] with
//! [`use_reactive_provider`] and [`use_reactive_state`]) through the same
//! hierarchy you record here.
//!
//! # Examples
//!
//! Provide a theme in a panel, then read it from a nested label:
//!
//! ```rust
//! use gpui::{div, prelude::*, Context, Entity, Window};
//! use rsconnect_gpui::{
//!     ReactiveChild, ReactiveRender, ReactiveView, use_consume, use_provide_context,
//! };
//!
//! #[derive(Clone)]
//! struct Theme(&'static str);
//!
//! struct Label;
//!
//! impl ReactiveRender for Label {
//!     fn render(
//!         &mut self,
//!         _window: &mut Window,
//!         _cx: &mut Context<ReactiveView<Self>>,
//!     ) -> impl IntoElement {
//!         // The nearest Theme provided above this component.
//!         let theme = use_consume::<Theme, _>(_cx);
//!         div().child(format!("theme: {}", theme.0))
//!     }
//! }
//!
//! struct Panel {
//!     label: ReactiveChild<Label>,
//! }
//!
//! impl ReactiveRender for Panel {
//!     fn render(
//!         &mut self,
//!         _window: &mut Window,
//!         cx: &mut Context<ReactiveView<Self>>,
//!     ) -> impl IntoElement {
//!         // Calling this every render stores the latest value for the
//!         // subtree.
//!         use_provide_context(Theme("dark"), cx);
//!         div().child(self.label.clone())
//!     }
//! }
//!
//! fn setup(cx: &mut gpui::App) {
//!     let label = cx.new(|_| ReactiveView::new(Label));
//!     let _panel = cx.new(|_| ReactiveView::new(Panel {
//!         label: ReactiveChild::new(label),
//!     }));
//! }
//! # fn main() {}
//! ```
//!
//! # Semantics
//!
//! - **Hierarchy:** embedding a child as [`ReactiveChild`] records its edge
//!   while the parent renders, before the child runs. Use [`link_component`]
//!   to record edges by hand for children you can't embed that way: plain
//!   gpui views or handles composed outside a render body. Embedding a
//!   component inside one that already renders inside it panics.
//! - **Nearest provider wins:** a lookup returns the first value of the
//!   requested type above the caller. You never read your own provided
//!   context through these calls; use that value directly.
//! - **Cleanup:** releasing an entity removes its registrations, and a lookup
//!   stops at a released ancestor.
//!
//! # Threading
//!
//! Like the rest of the crate, context lives in thread-local registries on the
//! gpui main thread, where views render. [`link_component`] may be called from
//! any thread that can see the entities, but lookups happen wherever the
//! consuming view renders.

use crate::view::{ReactiveRender, ReactiveView};
use gpui::{AnyWeakEntity, Context, Entity, EntityId, IntoElement, Subscription};
use std::any::{Any, TypeId};
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

/// One declared hierarchy edge: the child entity and the parent it renders
/// inside.
struct ParentEdge {
    parent_id: EntityId,
    /// Liveness probe for the parent entity. A released parent ends the walk,
    /// so context never flows through an ancestor that no longer exists.
    parent_alive: AnyWeakEntity,
}

/// A providing entity's context values, type-erased and cloned on the way out.
type ValueMap = HashMap<TypeId, Rc<dyn Any>>;

thread_local! {
    /// Declared hierarchy: child entity to the parent it renders inside.
    static PARENTS: RefCell<HashMap<EntityId, ParentEdge>> = RefCell::new(HashMap::new());
    /// Context values per providing entity.
    static CONTEXTS: RefCell<HashMap<EntityId, ValueMap>> = RefCell::new(HashMap::new());
    /// Entities whose release cleanup is armed. The subscription keeps the
    /// release listener registered; dropping the entry unregisters it, the
    /// same arrangement the reactive render binding uses.
    static ARMED: RefCell<HashMap<EntityId, Subscription>> = RefCell::new(HashMap::new());
    /// The component whose render body is running right now, published by the
    /// [`ReactiveView`] wrapper. A [`ReactiveChild`] embedded inside that body
    /// records its hierarchy edge against this handle while it becomes an
    /// element.
    static CURRENT_COMPONENT: RefCell<Option<CurrentComponent>> =
        const { RefCell::new(None) };
}

/// Who is rendering: the component whose render body is running, plus a
/// liveness probe for it.
#[derive(Clone)]
struct CurrentComponent {
    id: EntityId,
    alive: AnyWeakEntity,
}

/// Restores the previously published component when dropped, so a nested or
/// re-entrant render cannot leave a stale owner behind.
pub(crate) struct PublishGuard {
    previous: Option<CurrentComponent>,
}

impl Drop for PublishGuard {
    fn drop(&mut self) {
        CURRENT_COMPONENT.with(|slot| {
            *slot.borrow_mut() = self.previous.take();
        });
    }
}

/// Publish `cx`'s entity as the component currently rendering for the
/// duration of its render body. The [`ReactiveView`] wrapper calls this
/// around every [`ReactiveRender::render`](crate::ReactiveRender::render)
/// call; [`ReactiveChild`] reads the published handle when it becomes an
/// element inside the body.
pub(crate) fn publish_current_component<V: 'static>(cx: &Context<V>) -> PublishGuard {
    let current = CurrentComponent {
        id: cx.entity_id(),
        alive: AnyWeakEntity::from(cx.weak_entity()),
    };
    let previous = CURRENT_COMPONENT.with(|slot| slot.borrow_mut().replace(current));
    PublishGuard { previous }
}

/// Record a hierarchy edge from the component currently rendering, if any,
/// to `child_id`. [`ReactiveChild`] calls this when it becomes an element;
/// embedding outside a reactive render body records nothing, and those edges
/// are declared with [`link_component`].
pub(crate) fn record_rendered_child(child_id: EntityId) {
    let parent = CURRENT_COMPONENT.with(|slot| slot.borrow().clone());
    if let Some(parent) = parent {
        assert_acyclic(child_id, parent.id);
        PARENTS.with(|parents| {
            parents.borrow_mut().insert(
                child_id,
                ParentEdge {
                    parent_id: parent.id,
                    parent_alive: parent.alive,
                },
            );
        });
    }
}

/// Panic if the edge `child -> from` would close a loop: either `child` is
/// `from` itself, or `child` already sits above `from` in the declared
/// hierarchy. Both insertion paths ([`record_rendered_child`] and
/// [`link_component`]) check before writing, so the graph stays acyclic and
/// every lookup walk terminates by construction: each entity has at most one
/// parent edge, so a walk can only revisit an entity if the edges contain a
/// cycle.
fn assert_acyclic(child: EntityId, from: EntityId) {
    if child == from {
        panic!(
            "component cycle detected: entity {child:?} cannot render inside itself; \
             remove the embedding that places it in its own subtree"
        );
    }
    let mut current = from;
    while let Some((parent_id, alive)) = PARENTS.with(|parents| {
        parents
            .borrow()
            .get(&current)
            .map(|edge| (edge.parent_id, edge.parent_alive.is_upgradable()))
    }) {
        if parent_id == child {
            panic!(
                "component cycle detected: entity {child:?} already renders inside the \
                 hierarchy of entity {from:?}, so embedding it there would close a loop; \
                 break the mutual embedding so each component has one place in the \
                 hierarchy"
            );
        }
        if !alive {
            return;
        }
        current = parent_id;
    }
}

/// Declare that `child` renders inside `parent`'s component subtree.
///
/// Call this once per nesting level, typically right after creating the
/// entities. The edge persists for the lifetime of the entities, and linking
/// again re-parents the child.
///
/// Children you embed as [`ReactiveChild`] in a reactive render body need no
/// call: embedding records their edges while the parent renders. Use
/// [`link_component`] when the child is not on that path: a plain gpui view,
/// or a handle composed outside a render body.
///
/// Lookups walk upward through these edges: without a link, lookups from
/// that component find nothing above it. Linking a child under an entity
/// whose hierarchy already contains the child panics:
///
/// ```rust
/// use gpui::{Context, Entity, Window, div, prelude::*};
/// use rsconnect_gpui::{ReactiveRender, ReactiveView, link_component, use_provide_context};
///
/// struct Child;
///
/// impl ReactiveRender for Child {
///     fn render(
///         &mut self,
///         _window: &mut Window,
///         _cx: &mut Context<ReactiveView<Self>>,
///     ) -> impl IntoElement {
///         div()
///     }
/// }
///
/// struct Parent {
///     child: Entity<ReactiveView<Child>>,
/// }
///
/// fn setup(cx: &mut gpui::App) {
///     let child = cx.new(|_| ReactiveView::new(Child));
///     let parent = cx.new(|_| ReactiveView::new(Parent { child: child.clone() }));
///     link_component(&child, &parent);
/// }
/// # fn main() {}
/// ```
pub fn link_component<C: 'static, P: 'static>(child: &Entity<C>, parent: &Entity<P>) {
    assert_acyclic(child.entity_id(), parent.entity_id());
    let edge = ParentEdge {
        parent_id: parent.entity_id(),
        parent_alive: AnyWeakEntity::from(parent.downgrade()),
    };
    PARENTS.with(|parents| {
        parents.borrow_mut().insert(child.entity_id(), edge);
    });
}

/// A child entity whose embedding records the hierarchy edge automatically.
///
/// Embed a [`ReactiveChild`] in the parent's render body to record the
/// hierarchy edge while the parent renders, before the child runs. You can
/// then read context from that descendant on its first render.
///
/// The wrapper converts to gpui's element exactly as the bare entity would,
/// so `.child(self.handle.clone())` works unchanged. Only the field type
/// differs from a plain `Entity`. It derefs to the entity too, for observing
/// and updating the child directly.
///
/// Embedding the bare entity records nothing: only embeddings inside a
/// reactive render body record an edge. Declare children outside that path
/// with [`link_component`]. Embedding a component inside one that already
/// renders inside it panics.
///
/// ```rust
/// use gpui::{div, prelude::*, Context, Entity, Window};
/// use rsconnect_gpui::{ReactiveChild, ReactiveRender, ReactiveView};
///
/// struct Label;
///
/// impl ReactiveRender for Label {
///     fn render(
///         &mut self,
///         _window: &mut Window,
///         _cx: &mut Context<ReactiveView<Self>>,
///     ) -> impl IntoElement {
///         div()
///     }
/// }
///
/// struct Panel {
///     label: ReactiveChild<Label>,
/// }
///
/// fn setup(cx: &mut gpui::App) {
///     let label = cx.new(|_| ReactiveView::new(Label));
///     // Embedding as a ReactiveChild records the hierarchy edge while the
///     // panel renders.
///     let _panel = cx.new(|_| ReactiveView::new(Panel {
///         label: ReactiveChild::new(label),
///     }));
/// }
/// # fn main() {}
/// ```
pub struct ReactiveChild<V: 'static> {
    entity: Entity<ReactiveView<V>>,
}

impl<V: 'static> ReactiveChild<V> {
    /// Wrap a child's reactive entity. Create the entity with
    /// [`ReactiveView::new`] as usual, then wrap the handle here.
    pub fn new(entity: Entity<ReactiveView<V>>) -> Self {
        Self { entity }
    }

    /// The wrapped entity handle.
    pub fn entity(&self) -> &Entity<ReactiveView<V>> {
        &self.entity
    }
}

impl<V: 'static> Clone for ReactiveChild<V> {
    fn clone(&self) -> Self {
        Self {
            entity: self.entity.clone(),
        }
    }
}

impl<V: 'static> From<Entity<ReactiveView<V>>> for ReactiveChild<V> {
    fn from(entity: Entity<ReactiveView<V>>) -> Self {
        Self { entity }
    }
}

impl<V: 'static> std::ops::Deref for ReactiveChild<V> {
    type Target = Entity<ReactiveView<V>>;
    fn deref(&self) -> &Entity<ReactiveView<V>> {
        &self.entity
    }
}

impl<V: ReactiveRender + 'static> IntoElement for ReactiveChild<V> {
    type Element = <Entity<ReactiveView<V>> as IntoElement>::Element;

    fn into_element(self) -> Self::Element {
        record_rendered_child(self.entity.entity_id());
        self.entity.into_element()
    }
}

/// Provide `value` as context for the current component's subtree.
///
/// This call stores the value under the calling entity until that entity
/// releases, so calling it from the render body re-provides the latest value
/// on every render. Read it in a descendant with [`use_consume`] or
/// [`use_try_consume`], nearest provider first.
///
/// The value must be `Clone`: context stores one value and hands out copies.
/// A descendant reads a new value the next time it renders. To redraw
/// descendants when state changes, provide the state with
/// [`use_reactive_provider`](crate::use_reactive_provider) instead, whose
/// tracked reads subscribe the views that read it.
pub fn use_provide_context<T: Clone + 'static, V: 'static>(value: T, cx: &Context<V>) {
    let entity_id = cx.entity_id();
    ensure_armed(cx, entity_id);
    CONTEXTS.with(|contexts| {
        contexts
            .borrow_mut()
            .entry(entity_id)
            .or_default()
            .insert(TypeId::of::<T>(), Rc::new(value));
    });
}

/// Read the nearest ancestor-provided value of type `T`.
///
/// The lookup walks upward from the calling component and returns the first
/// value of type `T` above it. You never read your own provided context
/// through this call: use the value you provided directly.
///
/// Panics when no ancestor called [`use_provide_context`] for `T`. For a
/// lookup that reports absence instead, use [`use_try_consume`].
///
/// ```rust
/// use gpui::{Context, Window, div, prelude::*};
/// use rsconnect_gpui::{ReactiveRender, ReactiveView, use_consume};
///
/// #[derive(Clone)]
/// struct Theme(&'static str);
///
/// struct Label;
///
/// impl ReactiveRender for Label {
///     fn render(
///         &mut self,
///         _window: &mut Window,
///         cx: &mut Context<ReactiveView<Self>>,
///     ) -> impl IntoElement {
///         let theme = use_consume::<Theme, _>(cx);
///         div().child(theme.0)
///     }
/// }
/// # fn main() {}
/// ```
pub fn use_consume<T: Clone + 'static, V: 'static>(cx: &Context<V>) -> T {
    use_try_consume::<T, _>(cx).unwrap_or_else(|| {
        panic!(
            "use_consume::<{}> found no ancestor providing it: call \
             use_provide_context for the same type in an ancestor component, \
             and embed this component in that ancestor's render body as a \
             ReactiveChild (or connect the hierarchy with link_component)",
            std::any::type_name::<T>()
        )
    })
}

/// Read the nearest ancestor-provided value of type `T`, or `None` when no
/// ancestor called [`use_provide_context`] for that type.
///
/// Behaves like [`use_consume`] without the panic: the walk up the recorded
/// hierarchy either finds a value or reports absence.
pub fn use_try_consume<T: Clone + 'static, V: 'static>(cx: &Context<V>) -> Option<T> {
    lookup_context::<T>(cx.entity_id())
}

/// Walk upward from `start` through the declared hierarchy and return the
/// nearest ancestor-provided value of type `T`.
///
/// The walk skips `start` itself, stops at the first entity without a parent
/// edge, and stops at a released parent, removing the stale edge it finds so
/// later walks do not pass through dead entities again. Edges are checked for
/// cycles when they are recorded or linked, so the walk cannot spin.
pub(crate) fn lookup_context<T: Clone + 'static>(start: EntityId) -> Option<T> {
    let mut current = start;
    loop {
        // Read the edge without holding the borrow across the other registries.
        let edge = PARENTS.with(|parents| {
            parents
                .borrow()
                .get(&current)
                .map(|edge| (edge.parent_id, edge.parent_alive.is_upgradable()))
        });
        let (parent_id, parent_alive) = edge?;
        if !parent_alive {
            PARENTS.with(|parents| {
                parents.borrow_mut().remove(&current);
            });
            return None;
        }
        if let Some(value) = CONTEXTS.with(|contexts| {
            contexts
                .borrow()
                .get(&parent_id)
                .and_then(|values| values.get(&TypeId::of::<T>()))
                .and_then(|stored| stored.downcast_ref::<T>().cloned())
        }) {
            return Some(value);
        }
        current = parent_id;
    }
}

/// Drop every component-context registration for `entity_id`: its hierarchy
/// edge, its provided values, and the scopes of its provided states (disposed
/// through [`reactive_setup`](crate::reactive_setup)). Idempotent, so the
/// release listeners that can fire for one entity (the context arming and the
/// render binding's) are safe in either order: whichever runs first removes
/// the entries, the other finds nothing.
pub(crate) fn release_registrations(entity_id: EntityId) {
    crate::reactive_setup::dispose_provided_states(entity_id);
    CONTEXTS.with(|contexts| {
        contexts.borrow_mut().remove(&entity_id);
    });
    PARENTS.with(|parents| {
        parents.borrow_mut().remove(&entity_id);
    });
    ARMED.with(|armed| {
        armed.borrow_mut().remove(&entity_id);
    });
}

/// Arm the release cleanup for `entity_id` once: when the entity releases,
/// dispose the scopes of its provided states and drop its registrations.
///
/// The subscription is kept in [`ARMED`] for as long as the entry lives; the
/// cleanup removes the entry from within the release callback, which drops
/// the subscription, the same arrangement [`binding`](crate::binding) uses.
fn ensure_armed<V: 'static>(cx: &Context<V>, entity_id: EntityId) {
    if ARMED.with(|armed| armed.borrow().contains_key(&entity_id)) {
        return;
    }
    let release = cx.on_release(move |_this: &mut V, _cx: &mut gpui::App| {
        release_registrations(entity_id);
    });
    ARMED.with(|armed| {
        armed.borrow_mut().insert(entity_id, release);
    });
}
