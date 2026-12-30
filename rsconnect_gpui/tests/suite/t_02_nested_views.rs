use crate::common;

use common::{ScenarioFuture, close_and_quit, force_frame, yield_to_platform};
use gpui::{
    AnyWindowHandle, App, AsyncApp, Context, Entity, Window, WindowOptions, div, prelude::*, rgb,
};
use rsconnect::{Signal, signal};
use rsconnect_gpui::{ReactiveRender, ReactiveView};
use std::cell::Cell;
use std::rc::Rc;
use std::time::Duration;

struct Inner {
    value: Signal<i32>,
    render_count: Rc<Cell<usize>>,
}

impl ReactiveRender for Inner {
    fn render(
        &mut self,
        _window: &mut Window,
        _cx: &mut Context<ReactiveView<Self>>,
    ) -> impl IntoElement {
        self.render_count.set(self.render_count.get() + 1);

        div()
            .text_color(rgb(0xe0e0e0))
            .child(format!("Inner: {}", self.value.get()))
    }
}

struct Outer {
    inner: Entity<ReactiveView<Inner>>,
    label: Signal<String>,
    render_count: Rc<Cell<usize>>,
}

impl Outer {
    fn new(
        cx: &mut App,
        inner_value: Signal<i32>,
        inner_render_count: Rc<Cell<usize>>,
        label: Signal<String>,
        render_count: Rc<Cell<usize>>,
    ) -> Entity<ReactiveView<Self>> {
        let inner = cx.new(|_| {
            ReactiveView::new(Inner {
                value: inner_value,
                render_count: inner_render_count,
            })
        });
        cx.new(|_| {
            ReactiveView::new(Outer {
                inner,
                label,
                render_count,
            })
        })
    }
}

impl ReactiveRender for Outer {
    fn render(
        &mut self,
        _window: &mut Window,
        _cx: &mut Context<ReactiveView<Self>>,
    ) -> impl IntoElement {
        self.render_count.set(self.render_count.get() + 1);

        div()
            .size_full()
            .bg(rgb(0x1e1e1e))
            .text_color(rgb(0xe0e0e0))
            .child(self.inner.clone())
            .child(format!("Outer: {}", self.label.get()))
    }
}

fn nested_scenario(cx: &mut AsyncApp) -> ScenarioFuture<'_> {
    Box::pin(async move {
        let inner_value = signal(0);
        let outer_label = signal("first".to_string());
        let inner_render_count = Rc::new(Cell::new(0usize));
        let outer_render_count = Rc::new(Cell::new(0usize));

        let inner_rc = Rc::clone(&inner_render_count);
        let outer_rc = Rc::clone(&outer_render_count);
        let opening = cx.open_window(WindowOptions::default(), move |_window, ctx| {
            Outer::new(ctx, inner_value, inner_rc, outer_label, outer_rc)
        });
        let handle = opening
            .await
            .map_err(|err| format!("opening the window failed: {err}"))?;
        let any_handle = AnyWindowHandle::from(handle);

        yield_to_platform(cx, Duration::from_millis(600)).await;

        force_frame(cx, &any_handle)?;
        if inner_render_count.get() < 1 || outer_render_count.get() < 1 {
            return Err(
                "nested reactive views were not both rendered into the first frame".to_string(),
            );
        }

        let inner_notified = Rc::new(Cell::new(0u32));
        let outer_notified = Rc::new(Cell::new(0u32));
        let inner_obs = Rc::clone(&inner_notified);
        let outer_obs = Rc::clone(&outer_notified);
        let _observers = cx
            .update(|cx| {
                let inner_entity: Entity<ReactiveView<Inner>> = handle
                    .read(cx)
                    .map(|outer| outer.inner.clone())
                    .map_err(|err| format!("reading the root view failed: {err}"))?;
                let outer_entity: Entity<ReactiveView<Outer>> = handle
                    .entity(cx)
                    .map_err(|err| format!("reading the root entity failed: {err}"))?;
                Ok((
                    cx.observe(&inner_entity, move |_entity, _cx| {
                        inner_obs.set(inner_obs.get() + 1);
                    }),
                    cx.observe(&outer_entity, move |_entity, _cx| {
                        outer_obs.set(outer_obs.get() + 1);
                    }),
                ))
            })
            .map_err(|err: String| err)?;

        inner_value.set(7);
        if inner_notified.get() < 1 {
            return Err("the inner signal write did not notify the inner view".to_string());
        }
        if outer_notified.get() != 0 {
            return Err(format!(
                "the outer view must not be subscribed to the inner signal, but was notified {} time(s)",
                outer_notified.get()
            ));
        }
        force_frame(cx, &any_handle)?;
        if inner_render_count.get() < 2 {
            return Err("the inner update did not render into a new frame".to_string());
        }

        let inner_before = inner_notified.get();
        outer_label.set("second".to_string());
        if outer_notified.get() < 1 {
            return Err("the outer signal write did not notify the outer view".to_string());
        }
        if inner_notified.get() != inner_before {
            return Err("the outer signal write must not notify the inner view".to_string());
        }
        force_frame(cx, &any_handle)?;
        let outer_after = cx
            .update(|cx| {
                handle
                    .read(cx)
                    .map(|outer| (outer.label.get(), outer.render_count.get()))
                    .map_err(|err| format!("reading the root view failed: {err}"))
            })
            .map_err(|err: String| err)?;
        if outer_after.0 != "second" {
            return Err(format!(
                "expected outer label \"second\", got {:?}",
                outer_after.0
            ));
        }

        yield_to_platform(cx, Duration::from_millis(600)).await;
        close_and_quit(cx, &handle)
    })
}

#[test]
fn reactive_view_within_reactive_view() {
    common::run_gui_test(nested_scenario);
}
