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

pub type ScenarioFuture<'a> = Pin<Box<dyn Future<Output = Result<(), String>> + 'a>>;

pub fn force_frame(cx: &mut AsyncApp, handle: &AnyWindowHandle) -> Result<(), String> {
    cx.update(|cx| {
        cx.update_window(*handle, |_, window, cx| {
            window.draw(cx).clear(cx);
        })
    })
    .map_err(|err| format!("forcing a frame failed: {err}"))
}

pub async fn yield_to_platform(cx: &mut AsyncApp, duration: Duration) {
    if cfg!(feature = "windowed-tests") {
        cx.background_executor().timer(duration).await;
    } else {
        let _ = (cx, duration);
    }
}

pub fn close_window<V>(cx: &mut AsyncApp, handle: &WindowHandle<V>) -> Result<(), String>
where
    V: 'static + Render,
{
    cx.update(|cx| {
        handle
            .update(cx, |_, window, _| window.remove_window())
            .ok();
    });
    Ok(())
}

pub fn quit(cx: &mut AsyncApp) {
    cx.update(|cx| cx.quit());
}

pub fn close_and_quit<V>(cx: &mut AsyncApp, handle: &WindowHandle<V>) -> Result<(), String>
where
    V: 'static + Render,
{
    close_window(cx, handle)?;
    let remaining = cx.update(|cx| cx.windows().len());
    if remaining != 0 {
        return Err(format!(
            "expected 0 windows after closing, found {remaining}"
        ));
    }
    quit(cx);
    Ok(())
}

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
