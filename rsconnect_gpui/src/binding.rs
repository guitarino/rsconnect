//! The reactive render binding: the crate-internal machinery behind
//! [`ReactiveRender`](crate::view::ReactiveRender).
//!
//! The wrapper runs each render inside an rsconnect tracking context, so every
//! signal, computed, or reactive-struct read subscribes the view to that value.
//! When a subscribed value changes, an rsconnect effect owned by the binding
//! notifies the view's gpui entity, which redraws it.
//! Reads are re-collected on every render, so a view only stays subscribed to
//! what its *latest* render actually read; branches that stop reading a value
//! stop depending on it, exactly like [`rsconnect`](https://github.com/guitarino/rsconnect/tree/main/README.md)'s dynamic dependency
//! tracking.
//!
//! # How the binding works
//!
//! Each reactive view entity gets one binding, created lazily on its first
//! tracked render and stored in a thread-local registry keyed by
//! [`EntityId`]. The binding owns:
//!
//! - An [`rsconnect::Effect`] whose context the wrapper enters on every render.
//!   Each render replaces the previous effect, so nested effects created by a
//!   render body are disposed with it and never accumulate. The effect's body
//!   notifies the view entity; its first run is skipped because creating an
//!   effect is not a state change.
//! - A weak entity handle used as a liveness probe: once the view is gone, the
//!   binding disposes itself instead of notifying a dead entity.
//! - A gpui release listener ([`Context::on_release`](gpui::Context::on_release))
//!   that disposes the current effect, removes the registry entry, and drops
//!   any component-context registrations when the view entity is released, so
//!   the reactive graph returns to its baseline.
//!
//! # Notification transport
//!
//! rsconnect effects run synchronously inside `signal.set`, which typically
//! happens during a gpui dispatch (a click handler, an observer callback) where
//! the app state is already borrowed. Notifying therefore has two paths:
//!
//! - **Synchronous:** when the app is not borrowed (the write happened outside
//!   any gpui dispatch, in a timer task or plain code), the entity is notified
//!   immediately through [`AsyncApp::with_window`], which tries the borrow and
//!   reports failure instead of panicking.
//! - **Deferred:** when the app is borrowed (the write happened inside a
//!   dispatch), notification is handed to gpui's foreground executor and runs
//!   as soon as the current dispatch unwinds, within one event-loop turn, so
//!   the update reaches the view on the very next frame.
//!
//! Either way the redraw re-renders the view, which re-enters the binding's
//! tracking context and re-establishes subscriptions against fresh values.
//! Changes that arrive between a fire and the next render coalesce into that
//! one redraw, because the render always reads current state.
//!
//! # Threading
//!
//! rsconnect graphs and gpui apps are both single-threaded and live on the
//! same thread, so the registry is thread-local. Bindings must be created on
//! the thread that renders the view, the gpui main thread, which is where
//! [`Render::render`](gpui::Render::render) runs anyway.

use gpui::{AnyWeakEntity, AppContext, AsyncApp, Context, EntityId, Subscription};
use rsconnect::Effect;
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;

/// Per-view binding state, one entry per reactive view entity.
struct Binding {
    /// The rsconnect effect whose tracking context the [`ReactiveRender`]
    /// wrapper enters on every render. Its body notifies the view when a
    /// subscribed value changes. Each render replaces it so nested effects
    /// created by a render body never accumulate.
    effect: Effect,
    /// Shared by every effect version of this binding, so a deferred
    /// notification still reaches the entity after the effect was replaced.
    state: Rc<NotifyState>,
    /// The gpui release listener registered for the view entity. Held for as
    /// long as the registry entry lives; dropping the entry unregisters it.
    _release: Subscription,
}

/// State captured by the binding's effect body: everything needed to notify
/// the view without borrowing the view or the registry.
struct NotifyState {
    async_app: AsyncApp,
    weak: AnyWeakEntity,
    entity_id: EntityId,
}

thread_local! {
    static REGISTRY: RefCell<HashMap<EntityId, Binding>> = RefCell::new(HashMap::new());
}

/// Fetch the entity's binding effect for this render, creating the binding on
/// first use and replacing the previous render's effect afterwards: disposing
/// it tears down any nested effects the render body created, so they never
/// accumulate across renders.
///
/// Public to the crate so the [`ReactiveRender`](crate::view::ReactiveRender)
/// wrapper can enter the binding's context directly, without routing the
/// render body's opaque element type through a closure.
pub(crate) fn binding_for<V: 'static>(cx: &mut Context<V>, entity_id: EntityId) -> Effect {
    if let Some(effect) = REGISTRY.with(|registry| {
        let mut registry = registry.borrow_mut();
        let binding = registry.get_mut(&entity_id)?;
        binding.effect.dispose();
        binding.effect = notify_effect(&binding.state);
        Some(binding.effect)
    }) {
        return effect;
    }
    create_binding(cx, entity_id)
}

/// Create the binding for `entity_id`: the notify effect, the release listener,
/// and the registry entry. Returns the effect whose context the wrapper
/// enters on every render.
fn create_binding<V: 'static>(cx: &mut Context<V>, entity_id: EntityId) -> Effect {
    let state = Rc::new(NotifyState {
        async_app: cx.to_async(),
        weak: AnyWeakEntity::from(cx.weak_entity()),
        entity_id,
    });

    let effect = notify_effect(&state);

    // Deterministic cleanup: when the view entity is released, dispose the
    // current effect and drop the registry entry so the graph returns to
    // baseline. The lookup matters because renders replace the effect while
    // the entry lives.
    let release = cx.on_release(move |_this: &mut V, _cx: &mut gpui::App| {
        REGISTRY.with(|registry| {
            if let Some(binding) = registry.borrow_mut().remove(&entity_id) {
                binding.effect.dispose();
            }
        });
        // The entity's component-context registrations (hierarchy edge,
        // provided values, provided state scopes) go with it. Idempotent
        // with the context module's own release listener when the entity
        // provided state.
        crate::context::release_registrations(entity_id);
    });

    let binding = Binding {
        effect,
        state,
        _release: release,
    };
    // `Effect` is `Copy`: take the handle before the binding moves into the registry.
    let effect = binding.effect;
    REGISTRY.with(|registry| {
        registry.borrow_mut().insert(entity_id, binding);
    });
    effect
}

/// Build the notify effect for one render: its body delivers the first change
/// it sees and skips its own creation run, because creating an effect is not a
/// state change.
fn notify_effect(state: &Rc<NotifyState>) -> Effect {
    let state = Rc::clone(state);
    let fired = Cell::new(false);
    rsconnect::effect(move || {
        if fired.get() {
            deliver(&state);
        } else {
            fired.set(true);
        }
    })
}

/// Notify the view of a change: synchronously when the app is free, deferred
/// through the foreground executor when a gpui dispatch holds the borrow.
fn deliver(state: &Rc<NotifyState>) {
    if !state.weak.is_upgradable() {
        forget(state.entity_id);
        return;
    }
    if try_notify(state) {
        return;
    }
    // The app is borrowed (the write happened inside a gpui dispatch) or briefly
    // unavailable. Hand the notification to the foreground executor: it runs as
    // soon as the current dispatch unwinds, i.e. within one event-loop turn.
    let state = Rc::clone(state);
    let executor = state.async_app.foreground_executor().clone();
    executor
        .spawn(async move {
            if !state.weak.is_upgradable() {
                forget(state.entity_id);
                return;
            }
            // The dispatch has unwound by now, so the synchronous path succeeds.
            // If it still fails the window is gone or the app is quitting, and
            // there is nothing left to redraw.
            let mut async_app = state.async_app.clone();
            async_app.with_window(state.entity_id, |_, cx| cx.notify(state.entity_id));
        })
        .detach();
}

/// Attempt the synchronous notification. Returns `true` when the entity was
/// notified; `false` when the app is borrowed or the window is unavailable.
fn try_notify(state: &NotifyState) -> bool {
    let mut async_app = state.async_app.clone();
    async_app
        .with_window(state.entity_id, |_, cx| cx.notify(state.entity_id))
        .is_some()
}

/// Drop the registry entry for a dead entity (self-healing cleanup for the case
/// where the release listener did not run first).
fn forget(entity_id: EntityId) {
    REGISTRY.with(|registry| {
        registry.borrow_mut().remove(&entity_id);
    });
}
