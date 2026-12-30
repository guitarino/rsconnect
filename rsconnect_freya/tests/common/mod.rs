//! Shared test helpers: the headless Freya harness, the scenario contract,
//! and the two tier entry points. Scenario logic lives in `tests/suite/`;
//! this module only provides the plumbing every scenario needs.
//!
//! A scenario is written once and runs in whichever tier is selected:
//!
//! - **Headless** (plain `cargo test`, the default tier): a [`Harness`] drives
//!   Freya global tasks with a noop waker. The scenario body runs as a task
//!   that the pump re-polls; `Ctx::pace` yields between steps so observer
//!   effects interleave and notification coalescing matches Freya's batching.
//! - **Windowed** (`--features windowed-tests` with `RSCONNECT_FREYA_WINDOWED=1`):
//!   the `00_run_suite` target is a `harness = false` parent runner that spawns
//!   one fresh subprocess per scenario, so each runs on a process main thread,
//!   where winit allows an event loop to be built, isolated from the others.
//!   [`run_scenario`] picks this tier (or headless) from the env var and
//!   the feature; the same body runs inside a real Freya event loop, the UI
//!   renders the mirrored state, and `Ctx::pace` pauses long enough for each
//!   change to be watched on screen. The window closes itself when the body
//!   finishes (with a watchdog margin so a stuck body cannot leave it open
//!   forever). Because the loop is built by `launch` on the main thread, no
//!   platform-specific thread opt-in is needed anywhere.

#![allow(dead_code)]

use std::{
    cell::Cell,
    future::Future,
    pin::Pin,
    rc::Rc,
    time::{Duration, Instant},
};

use futures_util::task::noop_waker;

use freya::prelude::{Effect, Element, GlobalContexts, GlobalTasks, TaskHandle};
#[cfg(feature = "windowed-tests")]
use freya::prelude::{LaunchConfig, WindowConfig, launch};
use rsconnect_freya::FREYA_REMOTE;

/// Pause between visible steps in the windowed tier: long enough for a human
/// to watch each change land on screen.
const STEP_DELAY: Duration = Duration::from_millis(1200);
/// Pause between steps headless: the pump ticks every [`PUMP_TICK`], so this
/// guarantees observer effects run between scenario steps.
const HEADLESS_PACE: Duration = Duration::from_millis(8);
/// How often the headless pump re-polls every task.
const PUMP_TICK: Duration = Duration::from_millis(2);
/// A headless scenario that fails to finish in this long is stalled; panic
/// instead of hanging the test runner.
const HEADLESS_TIMEOUT: Duration = Duration::from_secs(30);
/// Windowed watchdog: close the window even if the scenario task died, so a
/// bug cannot leave a window open forever. Generous: unified scenarios run
/// many paced phases.
const WATCHDOG_MARGIN: Duration = Duration::from_secs(300);

/// Headless harness: registers `FREYA_REMOTE` and a global task pool on the
/// current thread, and unregisters both on drop, so each scenario subprocess
/// starts from clean rsconnect/Freya thread-local state.
pub struct Harness {
    globals: GlobalContexts,
    tasks: GlobalTasks,
}

impl Harness {
    /// Register the Freya remote and a headless task pool. Call before
    /// creating any rsconnect state so its signals get mirrored.
    pub fn new() -> Self {
        rsconnect::add_remote(FREYA_REMOTE);
        let globals = GlobalContexts::register();
        let tasks = globals.insert_context(GlobalTasks::new(noop_waker()));
        Self { globals, tasks }
    }

    /// Drive every spawned task one step. A Freya effect runs its first pass
    /// on the first poll after spawning and re-runs on a poll that follows a
    /// notification; repeated notifications coalesce into one re-run.
    pub fn poll(&self) {
        self.tasks.poll();
    }

    /// Spawn a global Freya effect: it runs `callback` inside its own
    /// reactive context (so tracked rsconnect reads inside subscribe it) and
    /// re-runs whenever something it read changes.
    pub fn spawn_effect(&self, callback: impl FnMut() + 'static) -> TaskHandle {
        Effect::create_global(callback)
    }

    /// Spawn a plain Freya task (any future). Scenario bodies run this way:
    /// the headless pump re-polls them alongside effects, and the windowed
    /// tier runs them on the real event loop.
    pub fn spawn_task(&self, future: impl Future<Output = ()> + 'static) -> TaskHandle {
        self.tasks.spawn(future)
    }
}

impl Drop for Harness {
    fn drop(&mut self) {
        // Cancel every effect task, unregister the remote (so a second harness
        // on this thread starts from an empty registry), then release the
        // thread's global contexts.
        self.tasks.clear();
        rsconnect::remove_remote(FREYA_REMOTE);
        self.globals.unregister();
    }
}

/// A future that completes after `dur`. Freya 0.5 has no timer primitive and
/// scenario tasks must not block the event loop, so a short-lived thread
/// sleeps and then wakes the task. The headless pump re-polls every task
/// regardless of wakes, so this works in both tiers.
pub fn sleep(dur: Duration) -> impl Future<Output = ()> {
    use std::{
        sync::Arc,
        sync::atomic::{AtomicBool, Ordering},
        task::Poll,
    };

    let done = Arc::new(AtomicBool::new(false));
    let scheduled = Cell::new(false);
    futures_util::future::poll_fn(move |cx| {
        if done.load(Ordering::Acquire) {
            return Poll::Ready(());
        }
        if !scheduled.get() {
            scheduled.set(true);
            let waker = cx.waker().clone();
            let done = done.clone();
            std::thread::spawn(move || {
                std::thread::sleep(dur);
                done.store(true, Ordering::Release);
                waker.wake();
            });
        }
        Poll::Pending
    })
}

/// What a scenario needs to know about the tier it runs in.
#[derive(Clone, Copy)]
pub struct Ctx {
    windowed: bool,
}

impl Ctx {
    /// True when a real Freya window is on screen.
    pub fn windowed(&self) -> bool {
        self.windowed
    }

    /// Pause between scenario steps. Windowed: [`STEP_DELAY`], so each change
    /// can be watched landing. Headless: [`HEADLESS_PACE`], just long enough
    /// for the pump to interleave observer effects between steps.
    pub async fn pace(&self) {
        sleep(if self.windowed {
            STEP_DELAY
        } else {
            HEADLESS_PACE
        })
        .await;
    }
}

/// One scenario: everything both tiers need. The `body` is written once and
/// runs in whichever tier is selected; `ui` renders the mirrored state through
/// a real window (ignored headless); `check` verifies what the mirrored state
/// delivered once the tier completes.
pub struct Scenario {
    /// Window title, so each scenario is identifiable on screen.
    pub title: &'static str,
    /// The window UI; required in the windowed tier, ignored headless.
    pub ui: Option<Box<dyn Fn() -> Element>>,
    /// The paced scenario steps, including observer-effect setup.
    pub body: Pin<Box<dyn Future<Output = ()> + 'static>>,
    /// Verification with real asserts, run after the tier completes in BOTH
    /// tiers; a failing assert panics and fails the test.
    pub verify: Box<dyn FnOnce()>,
}

/// True when the windowed tier should run: `RSCONNECT_FREYA_WINDOWED` set *and*
/// the `windowed-tests` feature compiled in. Warns (and falls back to headless)
/// if the env var is set without the feature.
fn windowed_enabled() -> bool {
    let env_set = std::env::var_os("RSCONNECT_FREYA_WINDOWED").is_some();
    if env_set && !cfg!(feature = "windowed-tests") {
        eprintln!(
            "RSCONNECT_FREYA_WINDOWED is set but the `windowed-tests` feature is \
             disabled; running headless. Enable it with `--features windowed-tests`."
        );
    }
    env_set && cfg!(feature = "windowed-tests")
}

/// Run one scenario in the selected tier. The suite runner (`00_run_suite`)
/// calls this in a fresh subprocess per scenario. The windowed tier must run
/// on the process main thread (winit only builds event loops there), which
/// each child process guarantees; headless runs on whatever thread calls it.
pub fn run_scenario(make: impl FnOnce(Ctx) -> Scenario) {
    if windowed_enabled() {
        run_windowed(make);
    } else {
        run_headless(make);
    }
}

fn run_headless(make: impl FnOnce(Ctx) -> Scenario) {
    let harness = Harness::new();
    // Destructure up front: the body future must own what it uses, and an
    // async move block would otherwise capture the whole scenario.
    let Scenario {
        title,
        ui: _,
        body,
        verify,
    } = make(Ctx { windowed: false });

    // Drive the scenario body as a task: the pump re-polls every task, so the
    // body's `pace().await` points yield to observer effects between steps.
    let done = Rc::new(Cell::new(false));
    let body_done = done.clone();
    harness.spawn_task(Box::pin(async move {
        body.await;
        body_done.set(true);
    }));

    let deadline = Instant::now() + HEADLESS_TIMEOUT;
    while !done.get() {
        harness.poll();
        if Instant::now() >= deadline {
            panic!("headless scenario `{title}` stalled: the body task never completed");
        }
        std::thread::sleep(PUMP_TICK);
    }
    // Let observer effects drain any trailing notifications before checking.
    for _ in 0..3 {
        harness.poll();
    }

    verify();
}

#[cfg(feature = "windowed-tests")]
fn run_windowed(make: impl FnOnce(Ctx) -> Scenario) {
    // A file may run several windowed scenarios back to back in one process;
    // start from an empty registry and tear down on the way out so each starts
    // clean (a prior scenario's remote/mirrors must not leak into the next).
    rsconnect::remove_remote(FREYA_REMOTE);
    rsconnect::add_remote(FREYA_REMOTE);
    let Scenario {
        title,
        ui,
        body,
        verify,
    } = make(Ctx { windowed: true });
    let ui = ui.unwrap_or_else(|| panic!("windowed scenario `{title}` must provide a UI"));

    launch(
        LaunchConfig::new()
            .with_window(WindowConfig::new(ui).with_title(title))
            .with_task(move |proxy| async move {
                body.await;
                // Close the window once the scenario body is done.
                let _ = proxy.post_callback(|ctx| ctx.exit()).await;
            })
            .with_task(|proxy| async move {
                // Watchdog: if the body panicked or hung, still close the
                // window so the test run terminates.
                sleep(WATCHDOG_MARGIN).await;
                let _ = proxy.post_callback(|ctx| ctx.exit()).await;
            }),
    );

    verify();
    rsconnect::remove_remote(FREYA_REMOTE);
}

#[cfg(not(feature = "windowed-tests"))]
fn run_windowed(_make: impl FnOnce(Ctx) -> Scenario) {
    // `windowed_enabled()` is always false without the feature, so this is
    // never called; the stub exists so `run_scenario` compiles either way.
    unreachable!("run_windowed requires the `windowed-tests` feature")
}
