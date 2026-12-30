use crate::common;

use common::{ScenarioFuture, close_and_quit, force_frame, yield_to_platform};
use gpui::{
    AnyWindowHandle, AsyncApp, Context, Entity, Window, WindowOptions, div, prelude::*, rgb,
};
use rsconnect_gpui::{ReactiveRender, ReactiveView};
use rsconnect_macros::reactive;
use std::cell::Cell;
use std::rc::Rc;
use std::time::Duration;

#[reactive(mode_state)]
struct ModeState {
    mode: i32,
    left: String,
    right: String,
}

struct ModeView {
    state: mode_state::Reactive,
}

impl ReactiveRender for ModeView {
    fn render(
        &mut self,
        _window: &mut Window,
        _cx: &mut Context<ReactiveView<Self>>,
    ) -> impl IntoElement {
        let text = if *self.state.get_mode() == 0 {
            self.state.get_left().to_string()
        } else {
            self.state.get_right().to_string()
        };
        div()
            .size_full()
            .bg(rgb(0x1e1e1e))
            .text_color(rgb(0xe0e0e0))
            .child(text)
    }
}

fn subscription_scenario(cx: &mut AsyncApp) -> ScenarioFuture<'_> {
    Box::pin(async move {
        let mut state = mode_state::Reactive::new(ModeState {
            mode: 0,
            left: "L1".to_string(),
            right: "R1".to_string(),
        });

        let state_for_view = state.clone();
        let opening = cx.open_window(WindowOptions::default(), move |_window, ctx| {
            ctx.new(|_| {
                ReactiveView::new(ModeView {
                    state: state_for_view,
                })
            })
        });
        let handle = opening
            .await
            .map_err(|err| format!("opening the window failed: {err}"))?;
        let any_handle = AnyWindowHandle::from(handle);

        force_frame(cx, &any_handle)?;

        let notified = Rc::new(Cell::new(0u32));
        let obs = Rc::clone(&notified);
        let _observer = cx
            .update(|cx| {
                let entity: Entity<ReactiveView<ModeView>> = handle
                    .entity(cx)
                    .map_err(|err| format!("reading the root entity failed: {err}"))?;
                Ok(cx.observe(&entity, move |_entity, _cx| {
                    obs.set(obs.get() + 1);
                }))
            })
            .map_err(|err: String| err)?;

        yield_to_platform(cx, Duration::from_millis(600)).await;

        state.change_right(|right| *right = "R2".to_string());
        if notified.get() != 0 {
            return Err(format!(
                "the view must not be subscribed to `right`, which the latest render did not read, but was notified {} time(s)",
                notified.get()
            ));
        }

        state.change_left(|left| *left = "L2".to_string());
        if notified.get() < 1 {
            return Err(
                "the view did not subscribe to `left`, which the latest render read".to_string(),
            );
        }
        force_frame(cx, &any_handle)?;
        yield_to_platform(cx, Duration::from_millis(600)).await;

        state.change_mode(|mode| *mode = 1);
        force_frame(cx, &any_handle)?;
        yield_to_platform(cx, Duration::from_millis(600)).await;

        let before = notified.get();
        state.change_left(|left| *left = "L3".to_string());
        if notified.get() != before {
            return Err(format!(
                "the view must drop its subscription to `left` once the latest render stops reading it, but it was notified {} more time(s)",
                notified.get() - before
            ));
        }

        state.change_right(|right| *right = "R3".to_string());
        if notified.get() <= before {
            return Err(
                "the view did not subscribe to `right`, which the latest render read".to_string(),
            );
        }
        force_frame(cx, &any_handle)?;

        yield_to_platform(cx, Duration::from_millis(600)).await;
        close_and_quit(cx, &handle)
    })
}

#[test]
fn subscriptions_follow_the_latest_render() {
    common::run_gui_test(subscription_scenario);
}
