//! rsconnect bindings for the vizia reactive system: a [`rsconnect::Remote`] that
//! mirrors rsconnect signals and computeds into `vizia_reactive` signals.
//!
//! The remote keeps a thread-local map from rsconnect node keys to mirrored
//! vizia signals. Each mirror is an rsconnect effect that reads the original
//! node (tracked) and writes a unit payload into the vizia signal, so vizia
//! effects that read the mirror re-run whenever the rsconnect value changes.
//! Reads of rsconnect signals are forwarded to the mirror as well, so a vizia
//! effect that reads an rsconnect signal subscribes to it.

use std::{cell::RefCell, collections::HashMap};

use vizia_reactive::{SignalRead, SignalWrite};

thread_local! {
    /// Mirrored vizia signal plus the rsconnect scope owning its mirror
    /// effect, per rsconnect node key.
    static SIGNAL_MAP: RefCell<HashMap<rsconnect::NodeKey, (vizia_reactive::Signal<Empty>, rsconnect::Scope)>> =
        RefCell::new(HashMap::new());
}

/// Payload of a mirrored signal. Mirrors carry no value, only change
/// notifications; `PartialEq` always reports `false` so every write notifies
/// vizia subscribers.
struct Empty;

impl PartialEq for Empty {
    fn eq(&self, _other: &Self) -> bool {
        false
    }
}

fn create_signal(key: rsconnect::NodeKey) {
    // try_with: remote hooks must survive thread-local destruction ordering
    // at thread exit (the mirror map may already be gone).
    let already = SIGNAL_MAP.try_with(|map| map.borrow().contains_key(&key));
    if already.unwrap_or(false) {
        return;
    }
    // Build the mirror OUTSIDE the map borrow: the effect below runs
    // immediately, and its body can re-enter the map (a computed getter
    // reads other rsconnect signals, which forwards reads here).
    let signal = vizia_reactive::Signal::new(Empty);
    let scope = rsconnect::scope(move || {
        rsconnect::effect(move || {
            // Track the original node: the mirror re-runs when it changes.
            rsconnect::read_signal_by_key(key);
            rsconnect::untrack(|| {
                *signal.write() = Empty;
            });
        });
    });
    let _ = SIGNAL_MAP.try_with(|map| {
        map.borrow_mut().entry(key).or_insert((signal, scope));
    });
}

fn read_signal(key: rsconnect::NodeKey) {
    // Reads performed by rsconnect-internal effects (during flushes and
    // cascades) must not subscribe the surrounding vizia effect: the read
    // belongs to the rsconnect effect, not to whatever vizia context is
    // lexically on the stack. Leaking that subscription makes vizia effects
    // re-run on internal reads, which loops forever when their body mutates
    // again. Legitimate vizia reads (Vizia effect bodies, including inside
    // `run_action` closures, where no rsconnect effect is executing) have no
    // rsconnect effect current and still forward and subscribe.
    if rsconnect::current_effect().is_some() {
        return;
    }
    let _ = SIGNAL_MAP.try_with(|signal_map| {
        if let Some((signal, _)) = signal_map.borrow().get(&key) {
            signal.read();
        }
    });
}

fn remove_signal(key: rsconnect::NodeKey) {
    // Take the entry out before disposing: the dispose runs cleanup code
    // that may re-enter the map.
    let scope = SIGNAL_MAP
        .try_with(|map| map.borrow_mut().remove(&key).map(|(_signal, scope)| scope))
        .ok()
        .flatten();
    if let Some(scope) = scope {
        scope.dispose();
    }
}

fn on_remote_cleanup() {
    // Clear the whole map and dispose every mirror scope. Scopes are collected
    // first and disposed outside the borrow so any cleanup code can re-enter
    // the map; rsconnect won't call back into this remote after removal.
    let scopes: Vec<rsconnect::Scope> = SIGNAL_MAP
        .try_with(|map| {
            let mut map = map.borrow_mut();
            let scopes = map.values().map(|(_signal, scope)| *scope).collect();
            map.clear();
            scopes
        })
        .unwrap_or_default();
    for scope in scopes {
        scope.dispose();
    }
}

/// The vizia remote: mirrors rsconnect state into `vizia_reactive` signals,
/// chains `untrack` and `run_action` through vizia's tracking and batching.
pub const VIZIA_REMOTE: rsconnect::Remote = rsconnect::Remote {
    create_signal,
    read_signal,
    remove_signal,
    untrack: |f| vizia_reactive::Runtime::with_effect(None, f),
    run_action: |f| vizia_reactive::Effect::batch(f),
    on_remote_cleanup,
};

#[cfg(test)]
mod tests {
    use std::{cell::Cell, rc::Rc};

    use rsconnect::{NodeKey, batch, effect, memo, run_action, scope, signal, untrack};
    use vizia_reactive::{Effect, SignalRead};

    use super::{Empty, SIGNAL_MAP, VIZIA_REMOTE};

    /// Register the vizia remote on this thread. Tests run on separate
    /// threads, so registrations never leak between them.
    fn use_vizia_remote() {
        rsconnect::add_remote(VIZIA_REMOTE);
    }

    /// Clone of the mirrored vizia signal for `key`, if one exists.
    fn mirror(key: NodeKey) -> Option<vizia_reactive::Signal<Empty>> {
        SIGNAL_MAP.with(|map| map.borrow().get(&key).map(|(signal, _)| *signal))
    }

    fn mirrored_count() -> usize {
        SIGNAL_MAP.with(|map| map.borrow().len())
    }

    /// A vizia effect with a plain `Fn()` body (vizia effects are updater
    /// functions; the previous-value slot is unused here).
    fn vizia_effect(f: impl Fn() + 'static) {
        Effect::<(), _>::new(move |_| f());
    }

    // ---------------------------------------------------------------------
    // Mirroring lifecycle
    // ---------------------------------------------------------------------

    #[test]
    fn signal_creation_is_mirrored() {
        use_vizia_remote();
        let s = signal(1);
        assert!(mirror(s.key()).is_some(), "signal was not mirrored");
    }

    #[test]
    fn computed_creation_is_mirrored() {
        use_vizia_remote();
        let source = signal(2);
        let doubled = memo(move || source.get() * 2);
        assert!(mirror(doubled.key()).is_some(), "computed was not mirrored");
    }

    #[test]
    fn disposing_a_signal_removes_its_mirror() {
        use_vizia_remote();
        let baseline = mirrored_count();
        let scope_handle = scope(|| {
            let s = signal(1);
            assert!(mirror(s.key()).is_some());
            let _ = s.get();
        });
        assert_eq!(mirrored_count(), baseline + 1);
        scope_handle.dispose();
        assert_eq!(
            mirrored_count(),
            baseline,
            "mirror outlived the disposed scope"
        );
    }

    #[test]
    fn mirrors_survive_while_the_node_is_alive() {
        use_vizia_remote();
        let (s, scope_handle) = rsconnect::scope_with(|| signal(1));
        assert!(mirror(s.key()).is_some());
        // Reads keep the mirror in place.
        for _ in 0..3 {
            let _ = s.get();
            assert!(mirror(s.key()).is_some());
        }
        scope_handle.dispose();
        assert!(mirror(s.key()).is_none());
    }

    #[test]
    fn thread_exit_with_live_mirrors_is_safe() {
        // Mirrors are thread-local on both sides; ending a thread with
        // undisposed mirrors must not panic (registry teardown ordering).
        std::thread::spawn(|| {
            use_vizia_remote();
            let s = signal(7);
            assert_eq!(s.get(), 7);
            // Never disposed: thread-exit cleanup must handle it.
        })
        .join()
        .expect("thread panicked");
    }

    // ---------------------------------------------------------------------
    // Change propagation: rsconnect -> vizia
    // ---------------------------------------------------------------------

    #[test]
    fn rsconnect_change_reruns_a_vizia_effect_on_the_mirror() {
        use_vizia_remote();
        let s = signal(1);
        let mirrored = mirror(s.key()).expect("mirror missing");

        let runs = Rc::new(Cell::new(0));
        let runs2 = runs.clone();
        vizia_effect(move || {
            let _ = mirrored.read();
            runs2.set(runs2.get() + 1);
        });
        assert_eq!(runs.get(), 1, "vizia effect did not run initially");

        s.set(2);
        assert_eq!(
            runs.get(),
            2,
            "vizia effect did not re-run on rsconnect change"
        );

        s.set(3);
        assert_eq!(runs.get(), 3);
    }

    #[test]
    fn rsconnect_change_propagates_through_computeds() {
        use_vizia_remote();
        let source = signal(1);
        let doubled = memo(move || source.get() * 2);
        let mirrored = mirror(doubled.key()).expect("mirror missing");

        let runs = Rc::new(Cell::new(0));
        let runs2 = runs.clone();
        vizia_effect(move || {
            let _ = mirrored.read();
            runs2.set(runs2.get() + 1);
        });
        assert_eq!(runs.get(), 1);

        source.set(5);
        assert_eq!(
            runs.get(),
            2,
            "computed change did not reach the vizia effect"
        );
    }

    #[test]
    fn disposing_a_signal_stops_its_mirrored_effects() {
        use_vizia_remote();
        let (s, scope_handle) = rsconnect::scope_with(|| signal(1));
        let mirrored = mirror(s.key()).expect("mirror missing");

        let runs = Rc::new(Cell::new(0));
        let runs2 = runs.clone();
        vizia_effect(move || {
            let _ = mirrored.read();
            runs2.set(runs2.get() + 1);
        });
        assert_eq!(runs.get(), 1);

        scope_handle.dispose();
        // The mirror is gone; further rsconnect writes (to the disposed node)
        // must not panic and must not resurrect the mirror.
        let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| s.set(2)));
        assert_eq!(
            runs.get(),
            1,
            "disposed signal still drove the vizia effect"
        );
        assert!(mirror(s.key()).is_none());
    }

    // ---------------------------------------------------------------------
    // Read forwarding: vizia effects subscribing to rsconnect signals
    // ---------------------------------------------------------------------

    #[test]
    fn vizia_effect_reading_an_rsconnect_signal_subscribes_to_it() {
        use_vizia_remote();
        let s = signal(1);

        let runs = Rc::new(Cell::new(0));
        let last = Rc::new(Cell::new(0));
        let (runs2, last2, s2) = (runs.clone(), last.clone(), s);
        vizia_effect(move || {
            last2.set(s2.get());
            runs2.set(runs2.get() + 1);
        });
        assert_eq!((runs.get(), last.get()), (1, 1));

        s.set(42);
        assert_eq!(
            (runs.get(), last.get()),
            (2, 42),
            "read forwarding did not subscribe the vizia effect"
        );
    }

    #[test]
    fn untracked_rsconnect_read_does_not_subscribe_a_vizia_effect() {
        use_vizia_remote();
        let s = signal(1);

        let runs = Rc::new(Cell::new(0));
        let (runs2, s2) = (runs.clone(), s);
        vizia_effect(move || {
            // The rsconnect read is untracked, and the remote chain must
            // suspend vizia tracking as well.
            let _ = untrack(|| s2.get());
            runs2.set(runs2.get() + 1);
        });
        assert_eq!(runs.get(), 1);

        s.set(2);
        assert_eq!(
            runs.get(),
            1,
            "untracked read still subscribed the vizia effect"
        );
    }

    #[test]
    fn untrack_chains_through_all_remotes() {
        // A recording remote alongside vizia verifies both hooks wrap the body.
        // Remote fields are fn pointers, so the recorder logs through a
        // thread-local rather than a captured cell.
        thread_local! {
            static MARKERS: std::cell::RefCell<Vec<String>> = const { std::cell::RefCell::new(Vec::new()) };
        }
        fn marker(s: &'static str) {
            MARKERS.with(|m| m.borrow_mut().push(s.to_string()));
        }
        fn markers() -> Vec<String> {
            MARKERS.with(|m| m.borrow().clone())
        }

        use_vizia_remote();
        let recorder = rsconnect::Remote {
            create_signal: |_| marker("create"),
            read_signal: |_| marker("read"),
            remove_signal: |_| marker("remove"),
            untrack: |f| {
                marker("untrack-enter");
                f();
                marker("untrack-exit");
            },
            run_action: |f| {
                marker("action-enter");
                f();
                marker("action-exit");
            },
            on_remote_cleanup: || marker("teardown"),
        };
        rsconnect::add_remote(recorder);

        let s = signal(1);
        assert!(markers().contains(&"create".to_string()));

        let _ = s.get();
        assert!(markers().contains(&"read".to_string()));

        let result = untrack(|| {
            marker("body");
            99
        });
        assert_eq!(result, 99);
        let log = markers();
        let body = log.iter().position(|x| x == "body").unwrap();
        assert!(log[..body].contains(&"untrack-enter".to_string()));
        assert!(log[body..].contains(&"untrack-exit".to_string()));

        let result = run_action(|| {
            marker("body");
            7
        });
        assert_eq!(result, 7);
        let log = markers();
        let body = log.iter().rposition(|x| x == "body").unwrap();
        assert!(log[..body].contains(&"action-enter".to_string()));
        assert!(log[body..].contains(&"action-exit".to_string()));

        // Disposal is forwarded to both remotes.
        let scope_handle = scope(|| {
            let scoped = signal(0);
            let _ = scoped.get();
        });
        scope_handle.dispose();
    }

    // ---------------------------------------------------------------------
    // run_action: transaction chaining across remotes
    // ---------------------------------------------------------------------

    #[test]
    fn run_action_batches_the_vizia_side_once() {
        use_vizia_remote();
        let a = signal(1);
        let b = signal(2);
        let (ma, mb) = (
            mirror(a.key()).expect("mirror a"),
            mirror(b.key()).expect("mirror b"),
        );

        // One vizia effect watching both mirrors: without remote batching it
        // would re-run once per rsconnect write (twice per action).
        let runs = Rc::new(Cell::new(0));
        let (runs2, ma2, mb2) = (runs.clone(), ma, mb);
        vizia_effect(move || {
            let _ = ma2.read();
            let _ = mb2.read();
            runs2.set(runs2.get() + 1);
        });
        assert_eq!(runs.get(), 1);

        run_action(|| {
            a.set(10);
            b.set(20);
        });
        assert_eq!(
            runs.get(),
            2,
            "vizia effects did not flush exactly once for the action"
        );

        // Writes outside an action still notify eagerly.
        a.set(11);
        assert_eq!(runs.get(), 3);
    }

    #[test]
    fn batch_chains_the_vizia_side_once() {
        // `batch` is an alias for `run_action`; pin that it batches the
        // remote side identically.
        use_vizia_remote();
        let a = signal(1);
        let b = signal(2);
        let (ma, mb) = (
            mirror(a.key()).expect("mirror a"),
            mirror(b.key()).expect("mirror b"),
        );

        let runs = Rc::new(Cell::new(0));
        let (runs2, ma2, mb2) = (runs.clone(), ma, mb);
        vizia_effect(move || {
            let _ = ma2.read();
            let _ = mb2.read();
            runs2.set(runs2.get() + 1);
        });
        assert_eq!(runs.get(), 1);

        batch(|| {
            a.set(10);
            b.set(20);
        });
        assert_eq!(
            runs.get(),
            2,
            "`batch` did not flush the vizia side exactly once"
        );
    }

    #[test]
    fn nested_run_action_flushes_once() {
        use_vizia_remote();
        let a = signal(1);
        let ma = mirror(a.key()).expect("mirror missing");

        let runs = Rc::new(Cell::new(0));
        let (runs2, ma2) = (runs.clone(), ma);
        vizia_effect(move || {
            let _ = ma2.read();
            runs2.set(runs2.get() + 1);
        });
        assert_eq!(runs.get(), 1);

        run_action(|| {
            a.set(2);
            run_action(|| {
                a.set(3);
            });
            a.set(4);
        });
        assert_eq!(runs.get(), 2, "nested actions flushed more than once");
    }

    #[test]
    fn run_action_returns_the_closure_result_through_the_chain() {
        use_vizia_remote();
        let s = signal(1);
        let out = run_action(|| {
            s.set(41);
            s.get() + 1
        });
        assert_eq!(out, 42);
    }

    #[test]
    fn run_action_keeps_rsconnect_effects_consistent() {
        // Regression: the remote chain must not disturb rsconnect's own
        // batching semantics.
        use_vizia_remote();
        let a = signal(1);
        let b = signal(2);
        let runs = Rc::new(Cell::new(0));
        let (runs2, a2, b2) = (runs.clone(), a, b);
        let _e = effect(move || {
            let _ = a2.get() + b2.get();
            runs2.set(runs2.get() + 1);
        });
        assert_eq!(runs.get(), 1);

        run_action(|| {
            a.set(10);
            b.set(20);
        });
        assert_eq!(runs.get(), 2, "rsconnect effect flushed more than once");
    }

    // ---------------------------------------------------------------------
    // Remote registry management
    // ---------------------------------------------------------------------

    #[test]
    fn removing_the_remote_stops_new_mirroring() {
        use_vizia_remote();
        let before = mirrored_count();
        rsconnect::remove_remote(VIZIA_REMOTE);

        let s = signal(1);
        assert!(mirror(s.key()).is_none(), "signal mirrored after removal");
        assert_eq!(mirrored_count(), before);

        // Reads and disposals of unmirrored nodes are safe no-ops.
        assert_eq!(s.get(), 1);
    }

    #[test]
    fn re_adding_the_remote_resumes_mirroring() {
        rsconnect::remove_remote(VIZIA_REMOTE); // never added: no-op
        use_vizia_remote();
        let s = signal(1);
        assert!(mirror(s.key()).is_some());
    }

    #[test]
    fn adding_the_remote_twice_keeps_one_mirror() {
        rsconnect::add_remote(VIZIA_REMOTE);
        rsconnect::add_remote(VIZIA_REMOTE);
        let before = mirrored_count();
        let s = signal(1);
        assert_eq!(mirrored_count(), before + 1);
        // Reads still work with the remote registered twice.
        assert_eq!(s.get(), 1);

        // Reads and changes still work; disposal removes the single mirror.
        let scope_handle = scope(|| {
            let s2 = signal(0);
            let _ = s2.get();
        });
        scope_handle.dispose();
        assert_eq!(mirrored_count(), before + 1);
    }

    #[test]
    fn effects_do_not_create_mirrors() {
        use_vizia_remote();
        let before = mirrored_count();
        let s = signal(1);
        let _e = effect(move || {
            let _ = s.get();
        });
        assert_eq!(
            mirrored_count(),
            before + 1,
            "only the signal should be mirrored"
        );
    }

    // ---------------------------------------------------------------------
    // Read-path forwarding semantics
    // ---------------------------------------------------------------------

    #[derive(Clone, Copy, Debug)]
    enum ReadPath {
        Peek,
        Read,
        With,
        WithUntracked,
        Get,
        GetUntracked,
        Track,
    }

    #[test]
    fn tracked_reads_forward_to_the_vizia_side() {
        // Tracked reads (get/read/with/track) subscribe the surrounding vizia
        // effect: it re-runs when the rsconnect value changes.
        use_vizia_remote();
        let s = signal(1);

        for path in [
            ReadPath::Get,
            ReadPath::Read,
            ReadPath::With,
            ReadPath::Track,
        ] {
            let runs = Rc::new(Cell::new(0));
            let (runs2, s2) = (runs.clone(), s);
            vizia_effect(move || {
                match path {
                    ReadPath::Read => {
                        let _ = s2.read();
                    }
                    ReadPath::With => {
                        let _ = s2.with(|v| *v);
                    }
                    ReadPath::Get => {
                        let _ = s2.get();
                    }
                    ReadPath::Track => s2.track(),
                    _ => unreachable!("tracked test got {path:?}"),
                }
                runs2.set(runs2.get() + 1);
            });
            assert_eq!(runs.get(), 1, "effect did not run for {path:?}");
            s.set(s.get() + 1);
            assert_eq!(
                runs.get(),
                2,
                "tracked read {path:?} did not subscribe the vizia effect"
            );
        }
    }

    #[test]
    fn untracked_reads_do_not_forward_to_the_vizia_side() {
        // Untracked reads (peek/get_untracked/with_untracked) opt out of
        // coupling: they must NOT subscribe the surrounding vizia effect,
        // matching what `untrack(|| get())` does. The effect runs once and
        // never re-runs when the value changes.
        use_vizia_remote();
        let s = signal(1);

        for path in [
            ReadPath::Peek,
            ReadPath::GetUntracked,
            ReadPath::WithUntracked,
        ] {
            let runs = Rc::new(Cell::new(0));
            let (runs2, s2) = (runs.clone(), s);
            vizia_effect(move || {
                match path {
                    ReadPath::Peek => {
                        let _ = s2.peek();
                    }
                    ReadPath::GetUntracked => {
                        let _ = s2.get_untracked();
                    }
                    ReadPath::WithUntracked => {
                        let _ = s2.with_untracked(|v| *v);
                    }
                    _ => unreachable!("untracked test got {path:?}"),
                }
                runs2.set(runs2.get() + 1);
            });
            assert_eq!(runs.get(), 1, "effect did not run for {path:?}");
            s.set(s.get() + 1);
            assert_eq!(
                runs.get(),
                1,
                "untracked read {path:?} subscribed the vizia effect"
            );
        }
    }

    #[test]
    fn vizia_effect_reading_an_rsconnect_computed_subscribes_to_it() {
        use_vizia_remote();
        let source = signal(2);
        let doubled = memo(move || source.get() * 2);

        let runs = Rc::new(Cell::new(0));
        let last = Rc::new(Cell::new(0));
        let (runs2, last2, doubled2) = (runs.clone(), last.clone(), doubled);
        vizia_effect(move || {
            last2.set(doubled2.get());
            runs2.set(runs2.get() + 1);
        });
        assert_eq!((runs.get(), last.get()), (1, 4));

        source.set(5);
        assert_eq!(
            (runs.get(), last.get()),
            (2, 10),
            "computed read forwarding did not subscribe the vizia effect"
        );
    }

    // ---------------------------------------------------------------------
    // Transactions in mixed contexts
    // ---------------------------------------------------------------------

    #[test]
    fn two_vizia_effects_each_flush_once_per_action() {
        use_vizia_remote();
        let a = signal(1);
        let b = signal(2);
        let (ma, mb) = (
            mirror(a.key()).expect("mirror a"),
            mirror(b.key()).expect("mirror b"),
        );

        let runs_a = Rc::new(Cell::new(0));
        let runs_b = Rc::new(Cell::new(0));
        let (ra2, ma2) = (runs_a.clone(), ma);
        let (rb2, mb2) = (runs_b.clone(), mb);
        vizia_effect(move || {
            let _ = ma2.read();
            ra2.set(ra2.get() + 1);
        });
        vizia_effect(move || {
            let _ = mb2.read();
            rb2.set(rb2.get() + 1);
        });
        assert_eq!((runs_a.get(), runs_b.get()), (1, 1));

        run_action(|| {
            a.set(10);
            b.set(20);
        });
        assert_eq!(
            (runs_a.get(), runs_b.get()),
            (2, 2),
            "each vizia effect should flush exactly once per action"
        );
    }

    #[test]
    fn run_action_inside_a_vizia_effect_is_safe_and_batches() {
        use_vizia_remote();
        let a = signal(1);
        let b = signal(2);

        let rsconnect_runs = Rc::new(Cell::new(0));
        let (rr2, a2, b2) = (rsconnect_runs.clone(), a, b);
        let _e = effect(move || {
            let _ = a2.get() + b2.get();
            rr2.set(rr2.get() + 1);
        });
        assert_eq!(rsconnect_runs.get(), 1);

        // The action runs while a vizia effect is executing: mirror effects
        // re-run and write vizia signals from inside it. The rsconnect effect
        // `_e` re-runs during the flush and reads `a`/`b`: those internal
        // reads must NOT subscribe the surrounding vizia effect (it reads no
        // rsconnect values itself), or the effect would re-run its action
        // forever.
        let vizia_runs = Rc::new(Cell::new(0));
        let (vr2, a3, b3) = (vizia_runs.clone(), a, b);
        vizia_effect(move || {
            run_action(|| {
                a3.set(10);
                b3.set(20);
            });
            vr2.set(vr2.get() + 1);
        });
        assert_eq!(
            rsconnect_runs.get(),
            2,
            "rsconnect side did not flush exactly once for the action run inside a vizia effect"
        );
        assert_eq!(
            vizia_runs.get(),
            1,
            "the vizia effect re-ran: internal rsconnect reads leaked a subscription"
        );
    }

    #[test]
    fn inline_flush_from_a_vizia_effect_does_not_leak_subscriptions() {
        // Same leak as the action case, but through a plain write: a write
        // from a vizia effect flushes rsconnect effects inline, and their
        // reads must not subscribe the surrounding vizia effect.
        use_vizia_remote();
        let a = signal(1);
        let b = signal(2);

        let rsconnect_runs = Rc::new(Cell::new(0));
        let (rr2, a2, b2) = (rsconnect_runs.clone(), a, b);
        let _e = effect(move || {
            let _ = a2.get() + b2.get();
            rr2.set(rr2.get() + 1);
        });
        assert_eq!(rsconnect_runs.get(), 1);

        let vizia_runs = Rc::new(Cell::new(0));
        let (vr2, a3) = (vizia_runs.clone(), a);
        vizia_effect(move || {
            a3.set(5); // flushes `_e` inline; its reads must not subscribe this effect
            vr2.set(vr2.get() + 1);
        });
        assert_eq!(vizia_runs.get(), 1);
        assert_eq!(rsconnect_runs.get(), 2);

        // With no leaked subscription, changing `b` must not re-run the
        // vizia effect (it never read `b` or its mirror).
        b.set(3);
        assert_eq!(
            vizia_runs.get(),
            1,
            "changing b re-ran the vizia effect: internal reads leaked a subscription"
        );
    }

    #[test]
    fn legit_read_inside_run_action_still_subscribes() {
        // The gate blocks reads performed BY rsconnect effects, not reads the
        // vizia effect performs itself inside an action closure: during the
        // closure no rsconnect effect is executing, so the read still forwards
        // and subscribes the surrounding vizia effect.
        use_vizia_remote();
        let s = signal(1);

        let runs = Rc::new(Cell::new(0));
        let last = Rc::new(Cell::new(0));
        let (runs2, last2, s2) = (runs.clone(), last.clone(), s);
        vizia_effect(move || {
            run_action(|| {
                last2.set(s2.get()); // legitimate read inside the action
            });
            runs2.set(runs2.get() + 1);
        });
        assert_eq!((runs.get(), last.get()), (1, 1));

        // The action's read subscribed the vizia effect to `s`, so a later
        // change re-runs it.
        s.set(9);
        assert_eq!(
            (runs.get(), last.get()),
            (2, 9),
            "a legitimate read inside an action did not subscribe the vizia effect"
        );
    }

    #[test]
    fn creating_a_computed_in_a_vizia_effect_does_not_leak_getter_reads() {
        // The computed's getter reads `source` while the mirror effect (an
        // rsconnect effect) is running, so those internal reads must not
        // subscribe the surrounding vizia effect.
        use_vizia_remote();
        let source = signal(2);

        let runs = Rc::new(Cell::new(0));
        let (runs2, source2) = (runs.clone(), source);
        vizia_effect(move || {
            // Creating the computed inside the vizia effect evaluates its
            // getter, which reads `source`. The effect itself never reads the
            // computed, so it has no legitimate subscription to anything here.
            let _doubled = memo(move || source2.get() * 2);
            runs2.set(runs2.get() + 1);
        });
        assert_eq!(runs.get(), 1);

        // The vizia effect never read `source` directly, so changing it must
        // not re-run the effect.
        source.set(5);
        assert_eq!(
            runs.get(),
            1,
            "the getter's internal read leaked a subscription to the vizia effect"
        );
    }

    #[test]
    fn untrack_and_run_action_compose_in_both_nesting_orders() {
        use_vizia_remote();
        let s = signal(1);

        // untrack inside an action: the read is untracked on both sides.
        let runs = Rc::new(Cell::new(0));
        let (runs2, s2) = (runs.clone(), s);
        vizia_effect(move || {
            run_action(|| {
                let _ = untrack(|| s2.get());
            });
            runs2.set(runs2.get() + 1);
        });
        assert_eq!(runs.get(), 1);
        s.set(2);
        assert_eq!(
            runs.get(),
            1,
            "untracked read inside an action still subscribed"
        );

        // action inside untrack: the action still batches the rsconnect side.
        let a = signal(0);
        let rsconnect_runs = Rc::new(Cell::new(0));
        let (rr2, a2) = (rsconnect_runs.clone(), a);
        let _e = effect(move || {
            let _ = a2.get();
            rr2.set(rr2.get() + 1);
        });
        assert_eq!(rsconnect_runs.get(), 1);
        untrack(|| {
            run_action(|| {
                a.set(5);
                a.set(6);
            });
        });
        assert_eq!(
            rsconnect_runs.get(),
            2,
            "action inside untrack lost its batching"
        );
    }

    // ---------------------------------------------------------------------
    // Disposal interactions
    // ---------------------------------------------------------------------

    #[test]
    fn disposal_inside_run_action_is_safe() {
        use_vizia_remote();
        let (s, scope_handle) = rsconnect::scope_with(|| signal(1));
        assert!(mirror(s.key()).is_some());

        run_action(|| {
            scope_handle.dispose();
        });
        assert!(
            mirror(s.key()).is_none(),
            "mirror survived disposal inside an action"
        );
    }

    #[test]
    fn nested_scope_disposal_tears_down_only_its_mirrors() {
        use_vizia_remote();
        let outer = signal(0);
        let (inner, inner_handle) = rsconnect::scope_with(|| signal(1));
        assert_eq!(mirrored_count(), 2);

        inner_handle.dispose();
        assert_eq!(mirrored_count(), 1);
        assert!(mirror(outer.key()).is_some());
        assert!(mirror(inner.key()).is_none());
    }

    #[test]
    fn graph_returns_to_baseline_after_full_disposal() {
        use_vizia_remote();
        let baseline = rsconnect::count();
        assert_eq!(mirrored_count(), 0);

        let scope_handle = scope(|| {
            for i in 0..10 {
                let s = signal(i);
                let c = memo(move || s.get() * 2);
                let _ = c.get();
            }
        });
        assert_eq!(mirrored_count(), 20);

        scope_handle.dispose();
        assert_eq!(mirrored_count(), 0, "mirrors leaked after disposal");
        assert_eq!(
            rsconnect::count(),
            baseline,
            "rsconnect graph leaked after disposal"
        );
    }

    #[test]
    fn removing_the_remote_tears_down_existing_mirrors() {
        // Removal stops future mirroring AND tears down mirrors created before
        // it, so nothing lingers until thread exit.
        use_vizia_remote();
        let (s, scope_handle) = rsconnect::scope_with(|| signal(1));
        assert!(mirror(s.key()).is_some());

        rsconnect::remove_remote(VIZIA_REMOTE);
        assert!(
            mirror(s.key()).is_none(),
            "mirror survived remote removal (leak)"
        );
        assert_eq!(mirrored_count(), 0);

        // Disposing the (now unmirrored) node is safe.
        scope_handle.dispose();
        assert_eq!(mirrored_count(), 0);

        // New signals are not mirrored while removed.
        let s2 = signal(2);
        assert!(mirror(s2.key()).is_none());
        assert_eq!(s2.get(), 2);
    }

    #[test]
    fn thread_runs_a_full_remote_workflow() {
        std::thread::spawn(|| {
            rsconnect::add_remote(VIZIA_REMOTE);
            let (s, scope_handle) = rsconnect::scope_with(|| signal(1));
            let mirrored = mirror(s.key()).expect("mirror missing");

            let runs = Rc::new(Cell::new(0));
            let runs2 = runs.clone();
            vizia_effect(move || {
                let _ = mirrored.read();
                runs2.set(runs2.get() + 1);
            });

            run_action(|| {
                s.set(2);
                s.set(3);
            });
            assert_eq!(runs.get(), 2);

            scope_handle.dispose();
            assert!(mirror(s.key()).is_none());
        })
        .join()
        .expect("thread panicked");
    }
}
