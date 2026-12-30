use crate::common;

use common::{ScenarioFuture, close_and_quit, close_window, force_frame, yield_to_platform};
use gpui::{
    AnyWindowHandle, AsyncApp, Context, Subscription, Window, WindowOptions, div, prelude::*, rgb,
};
use rsconnect_gpui::{ReactiveRender, ReactiveView};
use rsconnect_macros::{reactive, reactive_derived};
use std::cell::Cell;
use std::rc::Rc;
use std::time::Duration;

#[reactive(shared_state, shared_derived)]
struct SharedState {
    count: i32,
}

#[reactive_derived(shared_derived, shared_state)]
trait SharedDerived {
    fn label(&self) -> String {
        format!("Count: {}", *self.get_count())
    }
}

struct SharedCounterView {
    state: shared_state::Reactive,

    render_count: Rc<Cell<usize>>,
}

impl ReactiveRender for SharedCounterView {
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
            .child(self.state.get_label().to_string())
    }
}

fn shared_scenario(cx: &mut AsyncApp) -> ScenarioFuture<'_> {
    Box::pin(async move {
        let state = shared_state::Reactive::new(SharedState { count: 0 });

        let render_count_a = Rc::new(Cell::new(0usize));
        let render_count_b = Rc::new(Cell::new(0usize));
        let (cell_a, cell_b) = (Rc::clone(&render_count_a), Rc::clone(&render_count_b));
        let state_a = state.clone();
        let state_b = state.clone();

        let opening_a = cx.open_window(WindowOptions::default(), move |_window, ctx| {
            ctx.new(|_| {
                ReactiveView::new(SharedCounterView {
                    state: state_a,
                    render_count: cell_a,
                })
            })
        });
        let handle_a = opening_a
            .await
            .map_err(|err| format!("opening window A failed: {err}"))?;
        let any_a = AnyWindowHandle::from(handle_a);

        let opening_b = cx.open_window(WindowOptions::default(), move |_window, ctx| {
            ctx.new(|_| {
                ReactiveView::new(SharedCounterView {
                    state: state_b,
                    render_count: cell_b,
                })
            })
        });
        let handle_b = opening_b
            .await
            .map_err(|err| format!("opening window B failed: {err}"))?;
        let any_b = AnyWindowHandle::from(handle_b);

        yield_to_platform(cx, Duration::from_millis(600)).await;
        force_frame(cx, &any_a)?;
        force_frame(cx, &any_b)?;
        if render_count_a.get() < 1 || render_count_b.get() < 1 {
            return Err("the shared views were not both rendered".to_string());
        }

        let notified_a = Rc::new(Cell::new(0u32));
        let notified_b = Rc::new(Cell::new(0u32));
        let (observer_a, observer_b) = (Rc::clone(&notified_a), Rc::clone(&notified_b));
        let _sub_a: Subscription = cx
            .update(|cx| {
                let entity = handle_a
                    .entity(cx)
                    .map_err(|err| format!("reading root entity A failed: {err}"))?;
                Ok(cx.observe(&entity, move |_entity, _cx| {
                    observer_a.set(observer_a.get() + 1);
                }))
            })
            .map_err(|err: String| err)?;
        let _sub_b: Subscription = cx
            .update(|cx| {
                let entity = handle_b
                    .entity(cx)
                    .map_err(|err| format!("reading root entity B failed: {err}"))?;
                Ok(cx.observe(&entity, move |_entity, _cx| {
                    observer_b.set(observer_b.get() + 1);
                }))
            })
            .map_err(|err: String| err)?;

        let mut shared = state.clone();
        shared.change_count(|count| *count = 7);

        if notified_a.get() < 1 || notified_b.get() < 1 {
            return Err(format!(
                "the shared change did not notify both views: A={}, B={}",
                notified_a.get(),
                notified_b.get()
            ));
        }

        force_frame(cx, &any_a)?;
        force_frame(cx, &any_b)?;
        if render_count_a.get() < 2 || render_count_b.get() < 2 {
            return Err("the shared change did not re-render both views".to_string());
        }
        let label_a = cx
            .update(|cx| {
                handle_a
                    .read(cx)
                    .map(|view| view.state.get_label().to_string())
                    .ok()
            })
            .ok_or_else(|| "no root view A to read from".to_string())?;
        if label_a != "Count: 7" {
            return Err(format!("unexpected label in view A: {label_a}"));
        }
        let label_b = cx
            .update(|cx| {
                handle_b
                    .read(cx)
                    .map(|view| view.state.get_label().to_string())
                    .ok()
            })
            .ok_or_else(|| "no root view B to read from".to_string())?;
        if label_b != "Count: 7" {
            return Err(format!("unexpected label in view B: {label_b}"));
        }

        yield_to_platform(cx, Duration::from_millis(600)).await;

        close_window(cx, &handle_a)?;
        close_and_quit(cx, &handle_b)?;
        Ok(())
    })
}

#[test]
fn shared_reactive_state_fans_out_to_all_views() {
    common::run_gui_test(shared_scenario);
}
