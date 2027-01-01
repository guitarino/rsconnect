//! Remotes: bridges to other reactive systems.
//!
//! A [`Remote`] is a set of function pointers through which another reactive
//! library (a "remote", written in its own crate) copies rsconnect's graph:
//! signals/computeds get a remote signal on creation
//! ([`Remote::create_signal`]), reads are forwarded ([`Remote::read_signal`]),
//! and those remote signals are dropped with the node
//! ([`Remote::remove_signal`]). Tracking control (`untrack`) and batching
//! (`run_action`) are chained through every registered remote so both systems
//! agree on when effects re-run.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;

use crate::types::NodeKey;

/// The hook shape shared by every remote callback that wraps a closure:
/// `untrack` and `run_action` both take the remainder of the chain as a
/// `&dyn Fn()` and decide how to run it (suspend tracking, defer
/// notifications, ...).
type Hook = fn(&dyn Fn());

/// A descriptor for a bridge to another reactive system: one function pointer
/// per hook, and no field holding data. The remote library owns its per-node
/// state and teardown, so build it at runtime or export it as a `const`.
pub struct Remote {
    /// A signal or computed with this key was created in rsconnect: give the
    /// node its remote signal.
    pub create_signal: fn(NodeKey),
    /// The node with this key was read in rsconnect: forward the read so the
    /// remote's current effect subscribes to the remote signal. Only tracked
    /// reads call this; untracked reads (`peek`, `get_untracked`,
    /// `with_untracked`) opt out of coupling and do not forward.
    pub read_signal: fn(NodeKey),
    /// The node with this key is being removed: drop its remote signal.
    pub remove_signal: fn(NodeKey),
    /// Run `f` with dependency tracking suspended in both systems.
    pub untrack: Hook,
    /// Run `f` as a transaction: notifications in both systems are deferred
    /// until the outermost action completes, so effects flush once with a
    /// consistent state. Depth-counted; nested actions compose.
    pub run_action: Hook,
    /// Drop every remote signal this remote holds. [`remove_remote`] calls it so
    /// remote signals created before the removal are cleaned up immediately instead
    /// of lingering until the thread ends. Each remote clears its own state
    /// here; rsconnect knows nothing about a remote's internals.
    pub on_remote_cleanup: fn(),
}

/// Decides when a remote's effects run.
///
/// A remote copies rsconnect state into another reactive system as remote
/// signals. By default the remote writes them the moment your state changes,
/// so that system's effects run right away (some systems defer effect runs to
/// their next update). With a scheduler attached (see
/// [`RemoteOptions`]), the remote waits for the scheduler to write them: each
/// write goes to [`RemoteScheduler::schedule`], and the scheduler picks the
/// moment: the end of a frame, a drained queue, or inline. For example, a 3D
/// app shouldn't notify the UI about scene objects mid-frame due to
/// performance issues. You can use a [`RemoteScheduler`] to schedule those
/// updates for the end of the frame.
///
/// Implementations must:
///
/// - Run every scheduled closure exactly once, on the thread that registered
///   the remote. Remote signals and the handles they capture live in
///   thread-local storage and are neither `Send` nor `Sync`.
/// - Not call [`add_remote`] or [`remove_remote`] from inside `schedule` or
///   from a scheduled closure: the lookup that produced the scheduler holds
///   the registry, so re-registering mid-call would panic. Creating and
///   disposing rsconnect state from a scheduled closure is fine.
pub trait RemoteScheduler {
    /// Hand `fun` to the scheduler, to run on the current thread at a time
    /// the scheduler chooses.
    fn schedule(&self, fun: Box<dyn Fn()>);
}

/// Per-registration options for a remote, passed to [`add_remote_with_options`].
#[derive(Default)]
pub struct RemoteOptions {
    /// When set, the remote writes its remote signals through this scheduler
    /// instead of immediately, so you customize when the remote's effects run.
    /// `None`, the default and what [`add_remote`] registers, writes them as
    /// soon as your state changes.
    pub scheduler: Option<Box<dyn RemoteScheduler>>,
}

thread_local! {
    pub(crate) static REMOTE_REGISTRY: RefCell<Vec<(Remote, RemoteOptions)>> = const { RefCell::new(Vec::new()) };
}

thread_local! {
    /// Type-erased tracked read per live node, registered at creation.
    /// samara exposes key-based tracked reads only for signals; computeds
    /// need their typed handle, which only exists at construction, so the
    /// handle is captured in a closure here and dispatched by
    /// `track_node` (used by `read_signal_by_key`).
    static TRACKERS: RefCell<HashMap<NodeKey, Rc<dyn Fn()>>> = RefCell::new(HashMap::new());
}

/// Stash the tracked-read closure for `key` (signal or computed node).
/// Must run before the node is handed to remotes: the remote's own effects run
/// immediately at creation and read the node back through `track_node`.
pub(crate) fn register_tracker(key: NodeKey, track: impl Fn() + 'static) {
    TRACKERS.with(|trackers| {
        trackers.borrow_mut().insert(key, Rc::new(track));
    });
}

/// Track the node identified by `key` as a dependency of the active effect,
/// without naming its value type. No-op (panic swallowed) for dead nodes or
/// nodes that cannot currently be borrowed.
pub(crate) fn track_node(key: NodeKey) {
    // Clone the closure out before calling it: a computed getter may run user
    // code that creates nodes, which would re-enter the registry.
    let track = TRACKERS.with(|trackers| trackers.borrow().get(&key).cloned());
    if let Some(track) = track {
        let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(move || track()));
    }
}

/// Register a remote: from now on, every signal creation, read, disposal,
/// `untrack`, and `run_action` is forwarded to it.
pub fn add_remote(remote: Remote) {
    add_remote_with_options(remote, RemoteOptions { scheduler: None });
}

/// Register a remote with options: like [`add_remote`], but the registration
/// also carries a [`RemoteOptions`] value, such as a scheduler that decides
/// when the remote's effects run. Remote hooks read it back with
/// [`with_remote_options`].
pub fn add_remote_with_options(remote: Remote, options: RemoteOptions) {
    REMOTE_REGISTRY.with_borrow_mut(|registry| registry.push((remote, options)));
}

/// Run `fun` with the options `remote` was registered with, or `None` when it
/// is not registered on this thread. Remote hooks use this to reach the
/// scheduler their registration carried.
///
/// `fun` runs while the registry is borrowed: it must not add or remove
/// remotes (see [`RemoteScheduler`]).
pub fn with_remote_options<R, F: FnOnce(Option<&RemoteOptions>) -> R>(
    remote: &Remote,
    fun: F,
) -> R {
    REMOTE_REGISTRY.with_borrow(|registry| {
        (fun)(
            registry
                .iter()
                .find(|(x, _)| std::ptr::fn_addr_eq(x.read_signal, remote.read_signal))
                .map(|item| &item.1),
        )
    })
}

/// Unregister a remote. Identified by its `read_signal` function pointer;
/// removing a remote that was never added is a no-op. Remote signals created before
/// the removal are torn down immediately via the remote's `on_remote_cleanup`
/// hook, so nothing lingers.
pub fn remove_remote(remote: Remote) {
    // Leave the registry first, then tear down: once the remote is gone, no
    // disposal cleanup callback can reach it again, so teardown can't be
    // double-invoked for the same node.
    let removed = REMOTE_REGISTRY.with_borrow_mut(|registry| {
        registry
            .iter()
            .position(|(x, _)| std::ptr::fn_addr_eq(x.read_signal, remote.read_signal))
            .map(|i| registry.remove(i))
    });
    if let Some((remote, _)) = removed {
        (remote.on_remote_cleanup)();
    }
}

/// Tell every remote to drop its remote signal for `key`. Registered as an `on_cleanup`
/// callback at node creation, so it fires whenever the node is disposed.
/// The registry is looked up lazily, so remotes added after the node was
/// created still see the removal.
///
/// Skipped during thread-exit teardown: the whole graph (and every remote's
/// thread-local state) is being destroyed, so there is nothing left to tear
/// down, and remote hooks must not run against destructed thread-locals.
pub(crate) fn register_remote_cleanup(key: NodeKey) {
    samara_signals::on_cleanup(move || {
        if crate::dispose::is_shutting_down() {
            return;
        }
        let _ = TRACKERS.try_with(|trackers| {
            trackers.borrow_mut().remove(&key);
        });
        let _ = REMOTE_REGISTRY.try_with(|registry| {
            registry
                .borrow()
                .iter()
                .for_each(|(remote, _)| (remote.remove_signal)(key));
        });
    });
}

pub(crate) fn create_signal(key: NodeKey) {
    REMOTE_REGISTRY.with_borrow(|registry| {
        registry
            .iter()
            .for_each(|(remote, _)| (remote.create_signal)(key));
    });
}

pub(crate) fn read_signal(key: NodeKey) {
    REMOTE_REGISTRY.with_borrow(|registry| {
        registry
            .iter()
            .for_each(|(remote, _)| (remote.read_signal)(key));
    });
}

/// Wrap `inner` in each remote's hook, outermost first: the first remote's
/// hook receives a closure that chains into the second remote's hook, and so
/// on, until the innermost layer runs `inner`. Each hook decides how to run
/// the remainder (e.g. `untrack` suspends tracking around it, `run_action`
/// defers notifications around it).
fn chain_hooks<'a>(remotes: &[Hook], inner: Option<Box<dyn Fn() + 'a>>) {
    match remotes.split_first() {
        Some((hook, rest)) => {
            let inner = Cell::new(inner);
            let wrapper = Box::new(move || {
                if let Some(inner) = inner.take() {
                    chain_hooks(rest, Some(inner));
                }
            });
            hook(&wrapper);
        }
        None => {
            if let Some(inner) = inner {
                inner();
            }
        }
    }
}

/// Run `f` through the shared chain machinery: every remote's `pick` hook
/// wraps the remainder, and `f`'s result is stashed and handed back. The
/// hooks receive a `&dyn Fn()` (no return value), so the result travels
/// through the `RefCell` instead.
fn run_via_remotes<F, R>(f: F, pick: fn(&Remote) -> Hook) -> R
where
    F: FnOnce() -> R,
{
    let state = RefCell::new((Some(f), None));
    {
        let run = || {
            let pending = state.borrow_mut().0.take();
            if let Some(f) = pending {
                let result = f();
                state.borrow_mut().1 = Some(result);
            }
        };
        let hooks: Vec<Hook> = REMOTE_REGISTRY
            .with_borrow(|registry| registry.iter().map(|(remote, _)| pick(remote)).collect());
        chain_hooks(&hooks, Some(Box::new(&run)));
    }
    state
        .into_inner()
        .1
        .expect("remote chain never ran the wrapped closure")
}

/// Run `f` with tracking suspended in rsconnect and in every remote.
pub(crate) fn untrack_remotes<F, R>(f: F) -> R
where
    F: FnOnce() -> R,
{
    run_via_remotes(f, |remote| remote.untrack)
}

/// Run `f` as a transaction in rsconnect and in every remote: both systems
/// defer notifications until the outermost action completes.
pub(crate) fn run_action_remotes<F, R>(f: F) -> R
where
    F: FnOnce() -> R,
{
    run_via_remotes(f, |remote| remote.run_action)
}
