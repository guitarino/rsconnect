use crate::common;

use common::{ScenarioFuture, close_and_quit, force_frame, yield_to_platform};
use gpui::{
    AnyWindowHandle, AsyncApp, Context, Entity, Subscription, Window, WindowOptions, div,
    prelude::*, rgb,
};
use rsconnect::{Signal, signal};
use rsconnect_gpui::{ReactiveRender, ReactiveView};
use std::cell::Cell;
use std::rc::Rc;
use std::time::Duration;

struct Counter {
    count: Signal<i32>,

    render_count: Rc<Cell<usize>>,
}

impl ReactiveRender for Counter {
    fn render(
        &mut self,
        _window: &mut Window,
        cx: &mut Context<ReactiveView<Self>>,
    ) -> impl IntoElement {
        self.render_count.set(self.render_count.get() + 1);

        div()
            .size_full()
            .bg(rgb(0x1e1e1e))
            .text_color(rgb(0xe0e0e0))
            .child(
                div()
                    .id("increment")
                    .px_3()
                    .py_1()
                    .rounded_md()
                    .bg(rgb(0x3c3c3c))
                    .child("Increment")
                    .on_click(cx.listener(|this, _, _, _| {
                        this.count.update(|count| *count += 1);
                    })),
            )
            .child(format!("Count: {}", self.count.get()))
    }
}

fn counter_scenario(cx: &mut AsyncApp) -> ScenarioFuture<'_> {
    Box::pin(async move {
        let render_count = Rc::new(Cell::new(0usize));
        let view_render_count = Rc::clone(&render_count);

        let opening = cx.open_window(WindowOptions::default(), move |_window, ctx| {
            ctx.new(|_| {
                ReactiveView::new(Counter {
                    count: signal(0),
                    render_count: view_render_count,
                })
            })
        });
        let handle = opening
            .await
            .map_err(|err| format!("opening the window failed: {err}"))?;
        let any_handle = AnyWindowHandle::from(handle);

        yield_to_platform(cx, Duration::from_millis(600)).await;

        force_frame(cx, &any_handle)?;
        if render_count.get() < 1 {
            return Err("reactive view was never rendered".to_string());
        }
        let initial = cx
            .update(|cx| handle.read(cx).map(|view| view.count.get()).ok())
            .ok_or_else(|| "no root view to read from".to_string())?;
        if initial != 0 {
            return Err(format!("unexpected initial count: {initial}"));
        }

        let notified = Rc::new(Cell::new(0u32));
        let observer_count = Rc::clone(&notified);
        let _observer: Subscription = cx
            .update(|cx| {
                let entity: Entity<ReactiveView<Counter>> = handle
                    .entity(cx)
                    .map_err(|err| format!("reading the root entity failed: {err}"))?;
                Ok(cx.observe(&entity, move |_entity, _cx| {
                    observer_count.set(observer_count.get() + 1);
                }))
            })
            .map_err(|err: String| err)?;

        let count_handle = cx
            .update(|cx| handle.read(cx).map(|view| view.count).ok())
            .ok_or_else(|| "no root view to read from".to_string())?;
        count_handle.set(5);
        if notified.get() < 1 {
            return Err(
                "the signal write did not notify the wrapper entity synchronously".to_string(),
            );
        }

        force_frame(cx, &any_handle)?;
        if render_count.get() < 2 {
            return Err("the update did not render into a new frame".to_string());
        }
        let after_write = cx
            .update(|cx| handle.read(cx).map(|view| view.count.get()).ok())
            .ok_or_else(|| "no root view to read from".to_string())?;
        if after_write != 5 {
            return Err(format!(
                "expected count 5 after the write, got {after_write}"
            ));
        }
        yield_to_platform(cx, Duration::from_millis(600)).await;

        cx.update(|cx| {
            handle
                .update(cx, |view, _window, _cx| {
                    view.count.set(6);
                })
                .ok();
        });
        force_frame(cx, &any_handle)?;
        let after_handler = cx
            .update(|cx| handle.read(cx).map(|view| view.count.get()).ok())
            .ok_or_else(|| "no root view to read from".to_string())?;
        if after_handler != 6 {
            return Err(format!(
                "expected count 6 after the handler write, got {after_handler}"
            ));
        }

        yield_to_platform(cx, Duration::from_millis(600)).await;
        close_and_quit(cx, &handle)
    })
}

#[test]
fn reactive_view_counter_updates_without_manual_notify() {
    common::run_gui_test(counter_scenario);
}
