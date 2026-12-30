use crate::common;

use common::{ScenarioFuture, close_and_quit, force_frame, yield_to_platform};
use gpui::{
    AnyWindowHandle, AsyncApp, Context, Render, Window, WindowOptions, div, prelude::*, rgb,
};
use std::cell::Cell;
use std::rc::Rc;
use std::time::Duration;

struct Counter {
    count: i32,

    render_count: Rc<Cell<usize>>,
}

impl Counter {
    fn increment(&mut self) {
        self.count += 1;
    }
}

impl Render for Counter {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.render_count.set(self.render_count.get() + 1);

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
            .text_color(rgb(0xe0e0e0))
            .child(increment)
            .child(format!("Count: {}", self.count))
    }
}

fn counter_scenario(cx: &mut AsyncApp) -> ScenarioFuture<'_> {
    Box::pin(async move {
        let render_count = Rc::new(Cell::new(0usize));
        let view_render_count = Rc::clone(&render_count);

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

        yield_to_platform(cx, Duration::from_millis(600)).await;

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

        yield_to_platform(cx, Duration::from_millis(600)).await;

        let count = cx
            .update(|cx| handle.read(cx).map(|view| view.count).ok())
            .ok_or_else(|| "no root view to read from".to_string())?;
        if count != 2 {
            return Err(format!("expected count 2 after two clicks, got {count}"));
        }

        yield_to_platform(cx, Duration::from_millis(600)).await;

        close_and_quit(cx, &handle)
    })
}

#[test]
fn counter_increments_and_updates() {
    common::run_gui_test(counter_scenario);
}
