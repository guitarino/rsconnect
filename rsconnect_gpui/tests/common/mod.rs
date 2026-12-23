//! Shared GUI test harness for `rsconnect_gpui`'s integration tests.
//!
//! [`run_gui_test`] executes a scenario in whichever mode the build and
//! environment select:
//!
//! - **Headless (default):** gpui's `TestApp` harness: a real
//!   `App`/window/layout/draw pipeline, no screen, no native backend.
//! - **Windowed (opt-in):** gpui's native platform backend: a real window on
//!   a real display. Requires `--features windowed-tests` at compile time and
//!   `RSCONNECT_GPUI_WINDOWED=1` at run time; a half-enabled setup falls back
//!   to headless with an explanation instead of failing.
//!
//! A scenario is a plain function over `&mut AsyncApp` returning a boxed
//! [`ScenarioFuture`], so the same scenario body runs unchanged in both
//! modes. [`force_frame`], [`yield_to_platform`], and [`close_and_quit`] are
//! shared building blocks; see `../hello_world.rs` and `../counter.rs` for
//! usage.

use gpui::{AnyWindowHandle, AppContext, AsyncApp, Render, TestApp, WindowHandle};
use std::cell::Cell;
use std::future::Future;
use std::pin::Pin;
use std::rc::Rc;
use std::time::Duration;

#[cfg(feature = "windowed-tests")]
use gpui::App;
#[cfg(feature = "windowed-tests")]
use gpui_platform::application;

/// The future a scenario returns. Boxed so scenarios can be written as named
/// functions without higher-ranked return-position impl-trait gymnastics.
pub type ScenarioFuture<'a> = Pin<Box<dyn Future<Output = Result<(), String>> + 'a>>;

/// Force a synchronous frame through the real draw pipeline. This is what
/// gpui's own `TestAppWindow::draw` does internally, but it is reachable from
/// plain app code, so headless and windowed modes pump frames identically.
pub fn force_frame(cx: &mut AsyncApp, handle: &AnyWindowHandle) -> Result<(), String> {
    cx.update(|cx| {
        cx.update_window(*handle, |_, window, cx| {
            window.draw(cx).clear(cx);
        })
    })
    .map_err(|err| format!("forcing a frame failed: {err}"))
}

/// Yield to the platform event loop for `duration`.
///
/// In windowed mode this is a real wall-clock wait, giving the native loop
/// time to map the window and present frames; without it the whole scenario
/// can complete between two event-loop iterations and the window is never
/// displayed. Headless needs no yielding (frames are forced synchronously,
/// and `TestApp`'s scheduler does not fire timers awaited inside tasks), so
/// the wait is a no-op there.
pub async fn yield_to_platform(cx: &mut AsyncApp, duration: Duration) {
    if cfg!(feature = "windowed-tests") {
        cx.background_executor().timer(duration).await;
    } else {
        let _ = (cx, duration);
    }
}

/// Close the window, verify no windows remain, and quit the app so its run
/// loop returns.
pub fn close_and_quit<V>(cx: &mut AsyncApp, handle: &WindowHandle<V>) -> Result<(), String>
where
    V: 'static + Render,
{
    cx.update(|cx| {
        handle
            .update(cx, |_, window, _| window.remove_window())
            .ok();
    });
    let remaining = cx.update(|cx| cx.windows().len());
    if remaining != 0 {
        return Err(format!(
            "expected 0 windows after closing, found {remaining}"
        ));
    }
    cx.update(|cx| cx.quit());
    Ok(())
}

/// Run the scenario in the mode selected by feature and environment, panicking
/// with the scenario's error message on failure.
pub fn run_gui_test<F>(scenario: F)
where
    F: for<'a> FnOnce(&'a mut AsyncApp) -> ScenarioFuture<'a> + 'static,
{
    let want_windowed = std::env::var_os("RSCONNECT_GPUI_WINDOWED").is_some();

    #[cfg(feature = "windowed-tests")]
    if want_windowed {
        eprintln!(
            "running in WINDOWED mode via gpui_platform: a real window should appear briefly"
        );
        match run_windowed(scenario) {
            Ok(()) => return,
            Err(msg) => panic!("GUI test failed (windowed): {msg}"),
        }
    }

    #[cfg(not(feature = "windowed-tests"))]
    if want_windowed {
        eprintln!(
            "RSCONNECT_GPUI_WINDOWED is set but the `windowed-tests` feature is disabled; \
             running headless. Enable windowing with `cargo test --features windowed-tests`."
        );
    }

    match run_headless(scenario) {
        Ok(()) => {}
        Err(msg) => panic!("GUI test failed (headless): {msg}"),
    }
}

/// Headless bootstrap: run the scenario under gpui's `TestApp` harness.
fn run_headless<F>(scenario: F) -> Result<(), String>
where
    F: for<'a> FnOnce(&'a mut AsyncApp) -> ScenarioFuture<'a> + 'static,
{
    let outcome: Rc<Cell<Option<Result<(), String>>>> = Rc::new(Cell::new(None));
    let mut app = TestApp::new();
    {
        let slot = outcome.clone();
        app.update(|cx| {
            cx.spawn(async move |cx| {
                slot.set(Some(scenario(cx).await));
            })
            .detach();
        });
    }
    app.run_until_parked();
    outcome
        .replace(None)
        .unwrap_or_else(|| Err("the scenario task never completed".to_string()))
}

/// Windowed bootstrap: run the same scenario under gpui's native platform, in
/// a real window. `run` returns once the scenario quits the app.
#[cfg(feature = "windowed-tests")]
fn run_windowed<F>(scenario: F) -> Result<(), String>
where
    F: for<'a> FnOnce(&'a mut AsyncApp) -> ScenarioFuture<'a> + 'static,
{
    let outcome: Rc<Cell<Option<Result<(), String>>>> = Rc::new(Cell::new(None));
    let outcome_for_app = Rc::clone(&outcome);
    application().run(move |cx: &mut App| {
        let slot = outcome_for_app.clone();
        cx.spawn(async move |cx| {
            slot.set(Some(scenario(cx).await));
        })
        .detach();
    });
    outcome
        .replace(None)
        .unwrap_or_else(|| Err("the scenario task never completed".to_string()))
}
