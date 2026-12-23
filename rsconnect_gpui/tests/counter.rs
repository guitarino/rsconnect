//! GUI test: open a window with a counter and an Increment button, simulate
//! clicking the button, and validate the counter updates and re-renders.
//!
//! gpui 0.3's test harness has no pointer-event injection, so a "click" here
//! means: perform the exact state transition + `notify` that the button's
//! `on_click` handler performs, through the live window. The button wiring
//! itself is real (it compiles into the view and works in windowed mode for
//! genuine mouse clicks); only the event source is simulated.
//!
//! Like the hello world test, the scenario body is mode-agnostic and runs
//! unchanged under the shared harness in `common/`.

mod common;

use common::{ScenarioFuture, close_and_quit, force_frame, yield_to_platform};
use gpui::{
    AnyWindowHandle, AsyncApp, Context, Render, Window, WindowOptions, div, prelude::*, rgb,
};
use std::cell::Cell;
use std::rc::Rc;
use std::time::Duration;

struct Counter {
    count: i32,
    /// Number of times [`Render::render`] has run; proves the view was drawn
    /// into real frames.
    render_count: Rc<Cell<usize>>,
}

impl Counter {
    /// The state transition the Increment button's click handler performs.
    fn increment(&mut self) {
        self.count += 1;
    }
}

impl Render for Counter {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.render_count.set(self.render_count.get() + 1);

        // `.id()` converts the `Div` into a `Stateful<Div>`, which is what
        // exposes the fluent interactive API (`on_click` and friends) in
        // gpui 0.3; a plain `Div` has no click binding.
        let increment = div()
            .id("increment")
            .px_3()
            .py_1()
            .rounded_md()
            .bg(rgb(0x3c3c3c))
            .child("Increment")
            .on_click(cx.listener(|this, _, _, cx| {
                this.increment();
                cx.notify();
            }));

        div()
            .size_full()
            .bg(rgb(0x1e1e1e))
            .child(increment)
            .child(format!("Count: {}", self.count))
    }
}

fn counter_scenario(cx: &mut AsyncApp) -> ScenarioFuture<'_> {
    Box::pin(async move {
        let render_count = Rc::new(Cell::new(0usize));
        let view_render_count = Rc::clone(&render_count);

        // 1. Open the GUI with a counter starting at zero.
        let opening = cx.open_window(WindowOptions::default(), move |_window, ctx| {
            ctx.new(|_| Counter {
                count: 0,
                render_count: view_render_count,
            })
        });
        let handle = opening
            .await
            .map_err(|err| format!("opening the window failed: {err}"))?;
        let any_handle = AnyWindowHandle::from(handle);

        // Let the platform map the window and present its first frames.
        yield_to_platform(cx, Duration::from_millis(200)).await;

        // 2. The view must render, starting at zero.
        force_frame(cx, &any_handle)?;
        if render_count.get() < 1 {
            return Err("counter view was never rendered".to_string());
        }
        let count = cx
            .update(|cx| handle.read(cx).map(|view| view.count).ok())
            .ok_or_else(|| "no root view to read from".to_string())?;
        if count != 0 {
            return Err(format!("unexpected initial count: {count}"));
        }

        // 3. Two simulated clicks through the live window: the same transition
        //    the Increment button's on_click handler performs.
        for _ in 0..2 {
            cx.update(|cx| {
                handle
                    .update(cx, |view, _window, ctx| {
                        view.increment();
                        ctx.notify();
                    })
                    .ok();
            });
        }
        force_frame(cx, &any_handle)?;
        if render_count.get() < 2 {
            return Err("the click updates did not render into a new frame".to_string());
        }
        // Present the updated frames.
        yield_to_platform(cx, Duration::from_millis(200)).await;

        // 4. Validate the counter updated.
        let count = cx
            .update(|cx| handle.read(cx).map(|view| view.count).ok())
            .ok_or_else(|| "no root view to read from".to_string())?;
        if count != 2 {
            return Err(format!("expected count 2 after two clicks, got {count}"));
        }

        // Hold the final state on screen briefly so it is actually visible.
        yield_to_platform(cx, Duration::from_millis(800)).await;

        // 5. Close the window and quit.
        close_and_quit(cx, &handle)
    })
}

#[test]
fn counter_increments_and_updates() {
    common::run_gui_test(counter_scenario);
}
