//! Re-entrancy guard and thread-exit cleanup for node disposal.
//!
//! Two problems are addressed here:
//!
//! 1. **Re-entrant disposal.** A signal *value* or cleanup callback can own
//!    another reactive object whose `Drop` disposes a scope (e.g. a nested
//!    reactive struct stored inside a signal), re-entering the disposal path
//!    while an outer purge is in flight. The queue keeps those requests
//!    ordered: a nested dispose made during a purge is drained by the
//!    outermost call once it completes, so nested disposal finishes before
//!    the outer `dispose` returns and never interleaves with the outer purge.
//!
//! 2. **Undisposed objects at thread exit.** If the last strong reference to
//!    a reactive object is held by something inside the graph (e.g. an effect
//!    that was never disposed), the object would only drop while samara's
//!    `REACTIVE_SYSTEM` thread-local destructor is tearing the graph down,
//!    at which point any call back into the system panics with an
//!    `AccessError`.
//!
//!    Rust destroys thread-locals in reverse order of initialization (LIFO).
//!    Every node-creating entry point in this crate calls
//!    [`note_thread_usage`], which initializes samara's system first and then
//!    registers [`EXIT_STATE`]. The exit destructor therefore always runs
//!    *before* samara's own destructor, while the system is still alive: it
//!    raises [`SHUTTING_DOWN`] and runs a full `samara_signals::cleanup()`,
//!    disposing every scope and effect (firing `on_cleanup` callbacks).
//!    Disposes requested during that teardown see [`SHUTTING_DOWN`] and skip
//!    the samara call; their nodes are purged by the cleanup anyway.

use std::cell::{Cell, RefCell};

struct DisposeState {
    busy: bool,
    pending: Vec<samara_signals::NodeKey>,
}

thread_local! {
    static DISPOSE_STATE: RefCell<DisposeState> = const {
        RefCell::new(DisposeState {
            busy: false,
            pending: Vec::new(),
        })
    };

    /// Set once the thread-exit cleanup has started; see module docs.
    /// Const-initialized without drop glue, so it stays accessible during
    /// thread-local destruction.
    static SHUTTING_DOWN: Cell<bool> = const { Cell::new(false) };

    /// Registered (after samara's system) by [`note_thread_usage`]; its
    /// destructor performs the thread-exit cleanup.
    static EXIT_STATE: RefCell<Option<ExitCleanup>> = const { RefCell::new(None) };
}

struct ExitCleanup;

impl Drop for ExitCleanup {
    fn drop(&mut self) {
        // Runs before samara's REACTIVE_SYSTEM destructor (LIFO ordering):
        // the system is still alive, so give the whole graph its final
        // cleanup. Nested drops that try to dispose skip via SHUTTING_DOWN;
        // their nodes are purged by this cleanup regardless.
        SHUTTING_DOWN.with(|flag| flag.set(true));
        samara_signals::cleanup();
    }
}

/// Whether the thread-exit cleanup has started; see module docs.
pub(crate) fn is_shutting_down() -> bool {
    SHUTTING_DOWN.with(|flag| flag.get())
}

/// Registers the thread-exit cleanup for the current thread.
///
/// Must guarantee that samara's `REACTIVE_SYSTEM` is initialized *before*
/// [`EXIT_STATE`], so the exit destructor runs before samara's own
/// destructor; it initializes the system itself to make that invariant
/// independent of the call site. Call from every node-creating entry point.
pub(crate) fn note_thread_usage() {
    // Initializes REACTIVE_SYSTEM if this is the thread's first samara touch.
    samara_signals::count();
    EXIT_STATE.with(|state| {
        let mut state = state.borrow_mut();
        if state.is_none() {
            *state = Some(ExitCleanup);
        }
    });
}

/// Resets the busy flag if the drain unwinds (a panic mid-dispose must not
/// wedge the thread: later disposals would otherwise be queued forever).
struct BusyReset<'a>(&'a RefCell<DisposeState>);

impl Drop for BusyReset<'_> {
    fn drop(&mut self) {
        self.0.borrow_mut().busy = false;
    }
}

/// Disposes `node`, deferring any nested dispose requests until this one
/// completes. Nodes removed from the arena in the meantime are skipped
/// (samara's dispose is idempotent for missing nodes). During thread-exit
/// cleanup, disposal is skipped entirely; the cleanup purges everything.
pub(crate) fn dispose_node(node: samara_signals::NodeKey) {
    if SHUTTING_DOWN.with(|flag| flag.get()) {
        return;
    }
    // try_with: a disposal can arrive after DISPOSE_STATE has been destroyed
    // but before the thread-exit cleanup runs, when a reactive handle owned by
    // another runtime's thread-local (a #[reactive] struct captured in a Floem
    // effect closure, say) drops during thread teardown. The exit cleanup runs
    // afterwards and disposes every node anyway, so skipping here loses
    // nothing; touching the destroyed state would panic mid-drop and abort.
    let _ = DISPOSE_STATE.try_with(|state| {
        let mut node = node;
        loop {
            {
                let mut st = state.borrow_mut();
                if st.busy {
                    // A dispose is already purging: queue this node for the
                    // outermost call to drain.
                    st.pending.push(node);
                    return;
                }
                st.busy = true;
            }
            // The borrow is released here; the reset guard only matters on
            // the panic path.
            let _reset = BusyReset(state);
            samara_signals::Scope::new(node).dispose();
            match state.borrow_mut().pending.pop() {
                Some(next) => node = next,
                None => return,
            }
        }
    });
}
