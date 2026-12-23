//! GUI test: open a window, render "Hello world", verify it was rendered,
//! update it, read the update back, then close it.
//!
//! The scenario body is mode-agnostic: it runs unchanged under the shared
//! harness in `common/`, either headless (`TestApp`) or windowed (gpui's
//! native backend; see `common/mod.rs` for the opt-in gates).

mod common;

use common::{ScenarioFuture, close_and_quit, force_frame, yield_to_platform};
use gpui::{
    AnyWindowHandle, AsyncApp, Context, Render, Window, WindowOptions, div, prelude::*, rgb,
};
use std::cell::Cell;
use std::rc::Rc;
use std::time::Duration;

struct HelloWorld {
    text: String,
    /// Number of times [`Render::render`] has run; proves the view was drawn
    /// into real frames.
    render_count: Rc<Cell<usize>>,
}

impl Render for HelloWorld {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        self.render_count.set(self.render_count.get() + 1);
        div().size_full().bg(rgb(0x1e1e1e)).child(self.text.clone())
    }
}

/// Read the root view's text through the live window.
fn read_text(cx: &mut AsyncApp, handle: &gpui::WindowHandle<HelloWorld>) -> Result<String, String> {
    cx.update(|cx| handle.read(cx).map(|view| view.text.clone()).ok())
        .ok_or_else(|| "no root view to read from".to_string())
}

fn hello_world_scenario(cx: &mut AsyncApp) -> ScenarioFuture<'_> {
    Box::pin(async move {
        let counter = Rc::new(Cell::new(0usize));
        let view_counter = Rc::clone(&counter);

        // 1. Open the GUI with a "Hello world" root view.
        let opening = cx.open_window(WindowOptions::default(), move |_window, ctx| {
            ctx.new(|_| HelloWorld {
                text: "Hello world".to_string(),
                render_count: view_counter,
            })
        });
        let handle = opening
            .await
            .map_err(|err| format!("opening the window failed: {err}"))?;
        let any_handle = AnyWindowHandle::from(handle);

        // Let the platform map the window and present its first frames.
        yield_to_platform(cx, Duration::from_millis(200)).await;

        // 2. The view must render into a real frame.
        force_frame(cx, &any_handle)?;
        if counter.get() < 1 {
            return Err("root view was never rendered".to_string());
        }

        // 3. Verify the displayed state round-trips through the live window.
        if read_text(cx, &handle)? != "Hello world" {
            return Err(format!(
                "unexpected initial state: {:?}",
                read_text(cx, &handle)
            ));
        }

        // 4. Update through the window like a real interaction would, then
        //    render the update into a new frame.
        cx.update(|cx| {
            handle
                .update(cx, |view, _window, ctx| {
                    view.text = "Hello world (updated)".to_string();
                    ctx.notify();
                })
                .ok();
        });
        force_frame(cx, &any_handle)?;
        if counter.get() < 2 {
            return Err("the update did not render into a new frame".to_string());
        }
        // Present the updated frame.
        yield_to_platform(cx, Duration::from_millis(200)).await;

        // 5. Verify the updated state reads back.
        if read_text(cx, &handle)? != "Hello world (updated)" {
            return Err(format!(
                "unexpected updated state: {:?}",
                read_text(cx, &handle)
            ));
        }

        // Hold the final state on screen briefly so it is actually visible.
        yield_to_platform(cx, Duration::from_millis(800)).await;

        // 6. Close the window and quit.
        close_and_quit(cx, &handle)
    })
}

#[test]
fn hello_world_opens_renders_and_closes() {
    common::run_gui_test(hello_world_scenario);
}
