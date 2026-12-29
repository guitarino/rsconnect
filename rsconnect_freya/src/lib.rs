//! # rsconnect_freya
//!
//! Freya bindings for [`rsconnect`]'s signals-based reactive state. Register
//! [`FREYA_REMOTE`] with [`rsconnect::add_remote`] before you create any
//! state. The binding then gives every signal and computed a mirrored remote
//! signal: a unit-payload Freya [`State`] standing in for the rsconnect node.
//! Every read of your signals, computeds, and `#[reactive]` structs inside a
//! Freya component render, effect, or task subscribes that context to the
//! node's mirrored remote signal. When rsconnect changes the value, the
//! component re-renders or the effect re-runs. You never have to touch these
//! mirrored remote signals yourself. Reads and writes stay ordinary rsconnect calls.
//!
//! When rsconnect changes a node, the binding writes its mirrored remote
//! signal, and the write notifies whatever Freya context subscribed. Component
//! renders re-render. Global and component effects re-run on the next task
//! poll, and repeated notifications between polls coalesce into a single
//! re-run. Tracked reads forward through the remote, so they subscribe.
//! Untracked reads (`peek`, `get_untracked`, and reads inside
//! [`rsconnect::untrack`]) opt out. `run_action` defers writes to mirrored
//! remote signals until the outermost action completes, so subscribers flush
//! once with the final state.
//!
//! See the [crate README](https://github.com/guitarino/rsconnect/tree/main/rsconnect_freya/README.md)
//! for a full application example and the subscription details.

use std::{
    cell::{Cell, RefCell},
    collections::{HashMap, HashSet},
    panic::{AssertUnwindSafe, catch_unwind, resume_unwind},
};

use freya::prelude::{ReactiveContext, State};
use generational_box::{AnyStorage, UnsyncStorage};
use rsconnect::{NodeKey, Scope};

thread_local! {
    /// Mirrored Freya state plus the rsconnect scope owning its mirror effect,
    /// per rsconnect node key.
    static SIGNAL_MAP: RefCell<HashMap<NodeKey, (State<()>, Scope)>> =
        RefCell::new(HashMap::new());

    /// Depth of active `untrack` hooks. Tracked reads forward as subscriptions
    /// only while this is zero.
    static UNTRACK_DEPTH: Cell<usize> = const { Cell::new(0) };

    /// Depth of active `run_action` hooks. Mirror writes are collected into
    /// [`PENDING_WRITES`] instead of applied while this is nonzero.
    static BATCH_DEPTH: Cell<usize> = const { Cell::new(0) };

    /// Nodes whose mirror write is deferred until the outermost action ends.
    static PENDING_WRITES: RefCell<HashSet<NodeKey>> = RefCell::new(HashSet::new());
}

/// Write a mirror. Freya notifies subscribers on every write regardless of the
/// value, so the unit payload carries change only. A failed write means the
/// mirror was torn down underneath us (thread-exit teardown), which is safe to
/// skip.
fn write_mirror(state: State<()>) {
    if let Some(mut value) = state.try_write_unchecked() {
        *value = ();
    }
}

fn create_signal(key: NodeKey) {
    // try_with: remote hooks must survive thread-local destruction ordering at
    // thread exit (the mirror map may already be gone).
    let already = SIGNAL_MAP.try_with(|map| map.borrow().contains_key(&key));
    if already.unwrap_or(false) {
        return;
    }
    // The mirror is a unit-payload State: Freya notifies on every write, and
    // the value readers need comes from rsconnect itself. create_global needs
    // no Freya scope, so mirrors work inside components, in global tasks, and
    // headless.
    let state = State::create_global(());
    // Build outside any map borrow: the mirror effect runs immediately below
    // and can re-enter these hooks (a computed getter reads other nodes).
    let scope = rsconnect::scope(move || {
        rsconnect::effect(move || {
            // Track the original node: the mirror re-runs when it changes.
            rsconnect::read_signal_by_key(key);
            // Freya writes notify subscribers through no rsconnect tracking,
            // so no untrack wrapper is needed around the write itself.
            if BATCH_DEPTH.with(|depth| depth.get()) > 0 {
                PENDING_WRITES.with(|pending| {
                    pending.borrow_mut().insert(key);
                });
            } else {
                write_mirror(state);
            }
        });
    });
    let _ = SIGNAL_MAP.try_with(|map| {
        map.borrow_mut().entry(key).or_insert((state, scope));
    });
}

fn read_signal(key: NodeKey) {
    // Reads performed by rsconnect-internal effects (mirror effects, computed
    // getters, flush cascades) must not subscribe the surrounding Freya
    // context: the read belongs to the rsconnect effect, not to whatever Freya
    // component or task is lexically on the stack. Leaking that subscription
    // makes Freya effects re-run on internal reads, which loops forever when
    // their body writes again. Legitimate Freya reads (component renders,
    // effect bodies, including inside `run_action` closures, where no rsconnect
    // effect is executing) have no rsconnect effect current and still forward.
    if rsconnect::current_effect().is_some() {
        return;
    }
    // Untracked reads opt out of the coupling, matching `untrack` on this side.
    if UNTRACK_DEPTH.with(|depth| depth.get()) > 0 {
        return;
    }
    let _ = SIGNAL_MAP.try_with(|map| {
        if let Some((state, _)) = map.borrow().get(&key) {
            // Subscribes the current Freya context (if any) to the mirror. The
            // value itself is read from rsconnect by the caller, so the
            // mirror's payload is discarded.
            let _ = state.try_read();
        }
    });
}

fn remove_signal(key: NodeKey) {
    PENDING_WRITES.with(|pending| {
        pending.borrow_mut().remove(&key);
    });
    // Take the entry out before disposing: disposal re-enters these hooks.
    let scope = SIGNAL_MAP
        .try_with(|map| map.borrow_mut().remove(&key).map(|(_state, scope)| scope))
        .ok()
        .flatten();
    if let Some(scope) = scope {
        scope.dispose();
    }
}

fn on_remote_cleanup() {
    PENDING_WRITES.with(|pending| pending.borrow_mut().clear());
    // Collect scopes first and dispose outside the borrow: disposal re-enters
    // the map, and rsconnect won't call back into this remote after removal.
    let scopes: Vec<Scope> = SIGNAL_MAP
        .try_with(|map| {
            let mut map = map.borrow_mut();
            let scopes = map.values().map(|(_state, scope)| *scope).collect();
            map.clear();
            scopes
        })
        .unwrap_or_default();
    for scope in scopes {
        scope.dispose();
    }
}

/// Apply every mirror write deferred by `run_action` once, with the final
/// rsconnect state, so subscribers flush exactly once per action.
fn flush_pending() {
    let keys: Vec<NodeKey> = PENDING_WRITES.with(|pending| pending.borrow_mut().drain().collect());
    for key in keys {
        // The mirror may have been disposed mid-action; skip missing entries.
        if let Ok(Some((state, _))) = SIGNAL_MAP.try_with(|map| map.borrow().get(&key).copied()) {
            write_mirror(state);
        }
    }
}

fn untrack(f: &dyn Fn()) {
    UNTRACK_DEPTH.with(|depth| depth.set(depth.get() + 1));

    // Freya has no "suspend tracking" switch, so the body runs with a
    // throwaway reactive context on top of the stack instead: any Freya read
    // inside subscribes it rather than the caller's real context, and it is
    // dropped with its subscriptions afterwards. The owner must outlive the
    // context, so both live to the end of this hook.
    let owner = UnsyncStorage::owner();
    let (_notification, throwaway) = ReactiveContext::new_for_async(&owner);

    // A panic inside the body is caught here and re-raised after the stack is
    // restored: `ReactiveContext::run` pops only on normal return, so letting a
    // panic escape would strand the throwaway context on the stack. This
    // matches samara's own Drop-guard-based untrack.
    let outcome = RefCell::new(None);
    let throwaway_for_run = throwaway.clone();
    ReactiveContext::run(throwaway_for_run, || {
        *outcome.borrow_mut() = Some(catch_unwind(AssertUnwindSafe(f)));
    });
    throwaway.clear_subscriptions();

    UNTRACK_DEPTH.with(|depth| depth.set(depth.get() - 1));
    if let Some(Err(payload)) = outcome.into_inner() {
        resume_unwind(payload);
    }
}

fn run_action(f: &dyn Fn()) {
    let depth = BATCH_DEPTH.with(|depth| {
        let next = depth.get() + 1;
        depth.set(next);
        next
    });

    // As in `untrack`, a panic must not strand the batching depth (which would
    // defer every later mirror write forever) or drop pending notifications:
    // catch, restore the depth, flush whatever changed, then re-raise.
    let outcome = RefCell::new(None);
    *outcome.borrow_mut() = Some(catch_unwind(AssertUnwindSafe(f)));
    BATCH_DEPTH.with(|depth| depth.set(depth.get() - 1));
    if depth == 1 {
        flush_pending();
    }
    if let Some(Err(payload)) = outcome.into_inner() {
        resume_unwind(payload);
    }
}

/// The Freya remote: gives every rsconnect signal and computed a mirrored
/// remote signal, a Freya `State<()>` standing in for the node. It chains
/// `untrack` and `run_action` through Freya's tracking and task notifications.
/// Register it with [`rsconnect::add_remote`] before you create state.
/// [`rsconnect::remove_remote`] tears down the mirrored remote signals created
/// while it was registered.
pub const FREYA_REMOTE: rsconnect::Remote = rsconnect::Remote {
    create_signal,
    read_signal,
    remove_signal,
    untrack,
    run_action,
    on_remote_cleanup,
};
