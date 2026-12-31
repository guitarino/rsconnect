//! # rsconnect_floem
//!
//! Floem bindings for [`rsconnect`]'s signals-based reactive state. Register
//! [`FLOEM_REMOTE`] with [`rsconnect::add_remote`] before you create any
//! state, and every read of your signals, computeds, and `#[reactive]` structs
//! inside a Floem view closure, effect, or event handler subscribes that
//! context to the value. When the value changes, the view updates or the
//! effect re-runs. You never have to write a notify call or manage a
//! subscription by hand. Reads and writes stay ordinary rsconnect calls.
//!
//! ```
//! use floem_reactive::Effect;
//! use rsconnect_floem::FLOEM_REMOTE;
//! use rsconnect_macros::reactive;
//!
//! #[reactive(counter)]
//! struct Counter {
//!     count: i32,
//! }
//!
//! fn main() {
//!     // Register before creating any rsconnect state, on every thread that uses it.
//!     rsconnect::add_remote(FLOEM_REMOTE);
//!
//!     let mut counter = counter::Reactive::new(Counter { count: 0 });
//!
//!     // A tracked read inside a Floem effect subscribes that effect to the value.
//!     let seen = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
//!     {
//!         // Clone the handles the closure needs into its own scope, shadowing
//!         // the outer ones.
//!         let counter = counter.clone();
//!         let log = seen.clone();
//!         Effect::new(move |_| log.borrow_mut().push(*counter.get_count()));
//!     }
//!
//!     // The write propagates on its own: the effect above runs again and sees 1.
//!     counter.change_count(|count| *count += 1);
//!     assert_eq!(*seen.borrow(), vec![0, 1]);
//!
//!     rsconnect::remove_remote(FLOEM_REMOTE);
//! }
//! ```
//!
//! The binding gives every signal and computed a mirrored remote signal: a
//! unit-payload Floem [`RwSignal`](floem_reactive::RwSignal) standing in for
//! the rsconnect node. When rsconnect changes a value, the binding writes the
//! node's mirror inside rsconnect's propagation, and Floem notifies whatever
//! subscribed. Views update and effects re-run at the end of the current
//! callback or batch, or immediately when no callback is running, so repeated
//! writes between two runs coalesce into a single re-run with the final value.
//!
//! Tracked reads forward through the remote, so they subscribe. Untracked
//! reads (`peek`, `get_untracked`, and reads inside [`rsconnect::untrack`])
//! opt out. [`rsconnect::run_action`] defers mirror writes until the outermost
//! action completes, then flushes them in one Floem batch, so subscribers run
//! once with the final state.
//!
//! See the [crate README](https://github.com/guitarino/rsconnect/tree/main/rsconnect_floem/README.md)
//! for a full windowed application example and the subscription details.

use std::{
    cell::{Cell, RefCell},
    collections::{HashMap, HashSet},
    panic::{AssertUnwindSafe, catch_unwind, resume_unwind},
};

use floem_reactive::{Effect, ReadSignal, Scope, SignalTrack, SignalUpdate, WriteSignal};
use rsconnect::NodeKey;

/// One rsconnect node's mirror: the Floem signal subscribers watch, the
/// rsconnect effect that keeps it current, and the two scopes that own them.
#[derive(Clone, Copy)]
struct Mirror {
    /// Subscribers attach here through tracked reads.
    read: ReadSignal<()>,
    /// The mirror effect and the flush write here.
    write: WriteSignal<()>,
    /// Owns the mirror signal. Disposing it kills the signal, and Floem
    /// disposes every effect still subscribed to it.
    floem_scope: floem_reactive::Scope,
    /// Owns the mirror effect. Disposing it stops the effect.
    rsconnect_scope: rsconnect::Scope,
}

thread_local! {
    /// Mirrors by rsconnect node key.
    static MIRRORS: RefCell<HashMap<NodeKey, Mirror>> = RefCell::new(HashMap::new());

    /// Depth of active `run_action` hooks. Mirror writes are staged into
    /// [`PENDING_WRITES`] instead of applied while this is nonzero.
    static BATCH_DEPTH: Cell<usize> = const { Cell::new(0) };

    /// Nodes whose mirror write is deferred until the outermost action ends.
    static PENDING_WRITES: RefCell<HashSet<NodeKey>> = RefCell::new(HashSet::new());
}

fn create_signal(key: NodeKey) {
    // The mirror effect runs immediately below and can re-enter this hook,
    // and a computed getter can run user code that reaches it again.
    let already = MIRRORS.try_with(|mirrors| mirrors.borrow().contains_key(&key));
    if already.unwrap_or(false) {
        return;
    }
    // Build everything outside any map borrow: the mirror effect runs
    // immediately, and a computed getter can run user code that creates
    // nodes, which would re-enter these hooks.
    //
    // The mirror is a unit-payload signal: Floem notifies subscribers on
    // every write regardless of the value, so the payload carries change
    // only. The value readers need comes from rsconnect itself.
    let floem_scope = Scope::new();
    let (read, write) = floem_scope.create_signal(());
    let rsconnect_scope = rsconnect::scope(move || {
        rsconnect::effect(move || {
            // Track the original node: this effect re-runs whenever it
            // changes.
            rsconnect::read_signal_by_key(key);
            // While an action batches, stage the write instead of applying
            // it. The outermost action flushes everything once, with the
            // final state.
            if BATCH_DEPTH.try_with(|depth| depth.get()).unwrap_or(0) > 0 {
                let _ = PENDING_WRITES.try_with(|pending| {
                    pending.borrow_mut().insert(key);
                });
            } else {
                write.set(());
            }
        });
    });
    // try_with: remote hooks must survive thread-local destruction ordering
    // at thread exit, where this map may already be gone.
    let _ = MIRRORS.try_with(|mirrors| {
        mirrors.borrow_mut().entry(key).or_insert(Mirror {
            read,
            write,
            floem_scope,
            rsconnect_scope,
        });
    });
}

fn read_signal(key: NodeKey) {
    // Reads performed by rsconnect-internal effects (mirror effects,
    // computed getters, flush cascades) must not subscribe the surrounding
    // Floem context: the read belongs to the rsconnect effect, not to
    // whatever view or effect is lexically on the stack. Leaking that
    // subscription makes Floem effects re-run on internal reads, which
    // loops forever when their body writes again. Legitimate Floem reads
    // (view closures, effect bodies, including inside `run_action` closures,
    // where no rsconnect effect is executing) have no rsconnect effect
    // current and still forward.
    if rsconnect::current_effect().is_some() {
        return;
    }
    let _ = MIRRORS.try_with(|mirrors| {
        if let Some(mirror) = mirrors.borrow().get(&key) {
            // Subscribes the current Floem effect (if any) to the mirror.
            // The value itself is read from rsconnect by the caller, so the
            // mirror's payload is never used.
            mirror.read.track();
        }
    });
}

fn remove_signal(key: NodeKey) {
    let _ = PENDING_WRITES.try_with(|pending| {
        pending.borrow_mut().remove(&key);
    });
    // Take the entry out before disposing: disposal re-enters these hooks.
    let mirror = MIRRORS
        .try_with(|mirrors| mirrors.borrow_mut().remove(&key))
        .ok()
        .flatten();
    if let Some(mirror) = mirror {
        // Stop the producer first, then destroy the channel: disposing the
        // rsconnect scope kills the mirror effect, and disposing the Floem
        // scope kills the mirror signal. Floem's signal disposal cleans up
        // every effect still subscribed to it, the same as when you dispose
        // one of Floem's own signals.
        mirror.rsconnect_scope.dispose();
        mirror.floem_scope.dispose();
    }
}

fn on_remote_cleanup() {
    let _ = PENDING_WRITES.try_with(|pending| pending.borrow_mut().clear());
    // Take every mirror out first and dispose outside the borrow: disposal
    // re-enters the map, and rsconnect won't call back into this remote
    // after removal.
    let mirrors: Vec<Mirror> = MIRRORS
        .try_with(|mirrors| {
            mirrors
                .borrow_mut()
                .drain()
                .map(|(_, mirror)| mirror)
                .collect()
        })
        .unwrap_or_default();
    for mirror in mirrors {
        mirror.rsconnect_scope.dispose();
        mirror.floem_scope.dispose();
    }
}

/// Apply every mirror write deferred by `run_action` once, with the final
/// rsconnect state, so subscribers run exactly once per action.
fn flush_pending() {
    let keys: Vec<NodeKey> = PENDING_WRITES.with(|pending| pending.borrow_mut().drain().collect());
    // One Floem batch for every staged write: each write queues its
    // subscribers, and the affected effects run once at the end of the batch
    // with the final state. A mirror disposed mid-action is missing from the
    // map; skip it.
    Effect::batch(|| {
        for key in keys {
            if let Some(mirror) = MIRRORS.with(|mirrors| mirrors.borrow().get(&key).copied()) {
                mirror.write.set(());
            }
        }
    });
}

fn untrack(f: &dyn Fn()) {
    // Floem suspends tracking by clearing the current effect for the
    // duration of the call, so every read inside subscribes nothing: rsconnect
    // reads find no Floem effect to subscribe through the mirror, and Floem
    // reads find none to subscribe directly. A panic restores the previous
    // effect, because Floem's untrack restores it through a drop guard.
    Effect::untrack(f);
}

fn run_action(f: &dyn Fn()) {
    let depth = BATCH_DEPTH.with(|depth| {
        let next = depth.get() + 1;
        depth.set(next);
        next
    });

    // A panic must not strand the batch depth, which would defer every later
    // mirror write forever, or drop pending notifications. Catch, restore
    // the depth, flush whatever changed, then re-raise.
    let outcome = catch_unwind(AssertUnwindSafe(f));
    BATCH_DEPTH.with(|depth| depth.set(depth.get() - 1));
    if depth == 1 {
        flush_pending();
    }
    if let Err(payload) = outcome {
        resume_unwind(payload);
    }
}

/// The Floem remote: gives every rsconnect signal and computed a mirrored
/// remote signal, a Floem `RwSignal<()>` standing in for the node. It chains
/// `untrack` and `run_action` through Floem's tracking suspension and
/// batching. Register it with [`rsconnect::add_remote`] before you create
/// state, on every thread that uses reactive state.
/// [`rsconnect::remove_remote`] tears down the mirrored remote signals created
/// while it was registered.
///
/// The mirrors live in thread-local storage, like rsconnect's graph and
/// Floem's runtime, and handles never cross threads. In an app, create state
/// on the thread that runs the event loop: Floem's unsync signals belong to
/// that thread, and the binding panics if another thread tries to mirror
/// state there.
pub const FLOEM_REMOTE: rsconnect::Remote = rsconnect::Remote {
    create_signal,
    read_signal,
    remove_signal,
    untrack,
    run_action,
    on_remote_cleanup,
};
