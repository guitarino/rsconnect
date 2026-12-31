//! Shared test helpers: the scenario contract and the two tier entry points.
//! Scenario logic lives in `tests/suite/`; this module only provides the
//! plumbing every scenario needs.
//!
//! A scenario is written once and runs in whichever tier is selected:
//!
//! - **Headless** (plain `cargo test`, the default tier): no window and no
//!   event loop. Floem effects run synchronously at the end of the outermost
//!   run or batch, so the scenario's steps are plain closures run back to
//!   back; everything they trigger has landed by the time the last step
//!   returns, and [`Scenario::verify`] asserts on the result.
//! - **Windowed** (`RSCONNECT_FLOEM_WINDOWED=1` with `--features
//!   windowed-tests`): the `00_run_suite` target is a `harness = false` parent
//!   runner that spawns one fresh subprocess per scenario, so each runs on a
//!   process main thread, where winit allows an event loop to be built,
//!   isolated from the others. [`run_scenario`] picks this tier (or headless)
//!   from the env var and the feature; the same steps run inside a real floem
//!   window, chained through [`floem::Timer`] so each change is watchable on
//!   screen. The window closes itself when the steps finish, with a watchdog
//!   margin so a stuck step cannot leave it open forever.

#![allow(dead_code)]

#[cfg(feature = "windowed-tests")]
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
    time::Duration,
};

use rsconnect_floem::FLOEM_REMOTE;

/// Pause between visible steps in the windowed tier: long enough for a human
/// to watch each change land on screen.
#[cfg(feature = "windowed-tests")]
const STEP_DELAY: Duration = Duration::from_millis(1200);
/// Windowed watchdog: quit even if a step panicked or hung, so the test run
/// terminates. Generous: unified scenarios run many paced steps.
#[cfg(feature = "windowed-tests")]
const WATCHDOG_MARGIN: Duration = Duration::from_secs(300);

/// Registers `FLOEM_REMOTE` for the scenario subprocess and removes it on
/// drop, so the next scenario on this thread starts from an empty registry.
/// Create reactive state only after the harness exists, so its signals get
/// mirrored.
pub struct Harness;

impl Harness {
    /// Register the Floem remote for the current thread.
    pub fn new() -> Self {
        rsconnect::add_remote(FLOEM_REMOTE);
        Self
    }
}

impl Drop for Harness {
    fn drop(&mut self) {
        rsconnect::remove_remote(FLOEM_REMOTE);
    }
}

/// What a scenario needs to know about the tier it runs in.
#[derive(Clone, Copy)]
pub struct Ctx {
    windowed: bool,
}

impl Ctx {
    /// True when a real floem window is on screen.
    pub fn windowed(&self) -> bool {
        self.windowed
    }
}

/// One scenario: everything both tiers need. The `steps` are written once and
/// run in whichever tier is selected; `ui` renders the state through a real
/// window (ignored headless); `verify` asserts what the state delivered once
/// the tier completes.
pub struct Scenario {
    /// Window title, so each scenario is identifiable on screen.
    pub title: &'static str,
    /// The window UI factory; required in the windowed tier, ignored headless.
    /// Typed per tier because `floem` is an optional dependency: headless
    /// builds have no view types to name.
    #[cfg(feature = "windowed-tests")]
    pub ui: Option<Box<dyn Fn() -> floem::AnyView>>,
    /// The paced scenario steps, including observer-effect setup. Headless
    /// runs them back to back; windowed chains them through timers.
    pub steps: Vec<Box<dyn FnMut()>>,
    /// Verification with real asserts, run after the tier completes in BOTH
    /// tiers; a failing assert panics and fails the test.
    pub verify: Box<dyn FnOnce()>,
}

/// The scenario's steps, shared between the timer chain and the runner.
#[cfg(feature = "windowed-tests")]
type StepChain = Rc<RefCell<Vec<Box<dyn FnMut()>>>>;

/// True when the windowed tier should run: `RSCONNECT_FLOEM_WINDOWED` set *and*
/// the `windowed-tests` feature compiled in. Warns (and falls back to headless)
/// if the env var is set without the feature.
fn windowed_enabled() -> bool {
    let env_set = std::env::var_os("RSCONNECT_FLOEM_WINDOWED").is_some();
    if env_set && !cfg!(feature = "windowed-tests") {
        eprintln!(
            "RSCONNECT_FLOEM_WINDOWED is set but the `windowed-tests` feature is \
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
    let _harness = Harness::new();
    let Scenario { steps, verify, .. } = make(Ctx { windowed: false });
    // Floem effects are synchronous: every mirror write and effect re-run a
    // step triggers has landed by the time the step returns.
    for mut step in steps {
        step();
    }
    verify();
}

#[cfg(feature = "windowed-tests")]
fn run_windowed(make: impl FnOnce(Ctx) -> Scenario) {
    use floem::{Application, Timer};

    // A process may run several windowed scenarios back to back; start from
    // an empty registry and tear down on the way out so each starts clean.
    rsconnect::remove_remote(FLOEM_REMOTE);
    rsconnect::add_remote(FLOEM_REMOTE);
    let Scenario {
        title,
        ui,
        steps,
        verify,
    } = make(Ctx { windowed: true });
    let ui = ui.unwrap_or_else(|| panic!("windowed scenario `{title}` must provide a UI"));

    // Chain the steps on the event loop, one per timer tick, then quit.
    let steps: StepChain = Rc::new(RefCell::new(steps));
    let index = Rc::new(Cell::new(0));
    schedule_steps(Rc::clone(&steps), Rc::clone(&index));

    // Watchdog: if a step panicked or hung, still quit so the run terminates.
    Timer::after(WATCHDOG_MARGIN, Application::quit);

    Application::launch(ui);

    verify();
    rsconnect::remove_remote(FLOEM_REMOTE);
}

/// Run step `index` after a [`STEP_DELAY`] tick, then schedule the next one.
/// After the last step, hold the window open one more step interval so the
/// final change renders and can be watched before quitting. Every step runs
/// on a timer tick inside the event loop, so the window's views are already
/// built when the first step lands.
#[cfg(feature = "windowed-tests")]
fn schedule_steps(steps: StepChain, index: Rc<Cell<usize>>) {
    use floem::{Application, Timer};

    let i = index.get();
    if i >= steps.borrow().len() {
        Application::quit();
        return;
    }
    Timer::after(STEP_DELAY, move || {
        steps.borrow_mut()[i]();
        index.set(i + 1);
        if i + 1 >= steps.borrow().len() {
            Timer::after(STEP_DELAY, Application::quit);
        } else {
            schedule_steps(steps, index);
        }
    });
}

#[cfg(not(feature = "windowed-tests"))]
fn run_windowed(_make: impl FnOnce(Ctx) -> Scenario) {
    // `windowed_enabled()` is always false without the feature, so this is
    // never called; the stub exists so `run_scenario` compiles either way.
    unreachable!("run_windowed requires the `windowed-tests` feature")
}
