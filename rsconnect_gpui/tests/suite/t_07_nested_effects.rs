use crate::common;

use common::{ScenarioFuture, close_and_quit, force_frame, yield_to_platform};
use gpui::{
    AnyWindowHandle, AsyncApp, Context, Entity, Window, WindowOptions, div, prelude::*, rgb,
};
use rsconnect::{effect, on_cleanup};
use rsconnect_gpui::{ReactiveRender, ReactiveView};
use rsconnect_macros::reactive;
use std::cell::Cell;
use std::rc::Rc;
use std::time::Duration;

#[reactive(nested_state)]
struct NestedState {
    dep: i32,
    label: String,
}

struct NestedEffectsView {
    state: nested_state::Reactive,
    nested_runs: Rc<Cell<usize>>,
    cleanups: Rc<Cell<usize>>,
    body_cleanups: Rc<Cell<usize>>,
    render_count: Rc<Cell<usize>>,
}

impl ReactiveRender for NestedEffectsView {
    fn render(
        &mut self,
        _window: &mut Window,
        _cx: &mut Context<ReactiveView<Self>>,
    ) -> impl IntoElement {
        self.render_count.set(self.render_count.get() + 1);

        let runs = Rc::clone(&self.nested_runs);
        let cleanups = Rc::clone(&self.cleanups);
        let state = self.state.clone();
        effect(move || {
            runs.set(runs.get() + 1);
            state.get_dep();
            let cleanups_handle = Rc::clone(&cleanups);
            on_cleanup(move || cleanups_handle.set(cleanups_handle.get() + 1));
        });

        let body_cleanups = Rc::clone(&self.body_cleanups);
        on_cleanup(move || body_cleanups.set(body_cleanups.get() + 1));

        div()
            .size_full()
            .bg(rgb(0x1e1e1e))
            .text_color(rgb(0xe0e0e0))
            .child(self.state.get_label().to_string())
    }
}

fn nested_effects_scenario(cx: &mut AsyncApp) -> ScenarioFuture<'_> {
    Box::pin(async move {
        let mut state = nested_state::Reactive::new(NestedState {
            dep: 0,
            label: "first".to_string(),
        });
        let nested_runs = Rc::new(Cell::new(0usize));
        let cleanups = Rc::new(Cell::new(0usize));
        let body_cleanups = Rc::new(Cell::new(0usize));
        let render_count = Rc::new(Cell::new(0usize));

        let state_for_view = state.clone();
        let nr = Rc::clone(&nested_runs);
        let cl = Rc::clone(&cleanups);
        let bc = Rc::clone(&body_cleanups);
        let rc = Rc::clone(&render_count);
        let opening = cx.open_window(WindowOptions::default(), move |_window, ctx| {
            ctx.new(|_| {
                ReactiveView::new(NestedEffectsView {
                    state: state_for_view,
                    nested_runs: nr,
                    cleanups: cl,
                    body_cleanups: bc,
                    render_count: rc,
                })
            })
        });
        let handle = opening
            .await
            .map_err(|err| format!("opening the window failed: {err}"))?;
        let any_handle = AnyWindowHandle::from(handle);

        yield_to_platform(cx, Duration::from_millis(600)).await;

        force_frame(cx, &any_handle)?;
        if nested_runs.get() < 1 || render_count.get() < 1 {
            return Err(
                "the view and its nested effect did not run into the first frame".to_string(),
            );
        }

        let notified = Rc::new(Cell::new(0u32));
        let obs = Rc::clone(&notified);
        let _observer = cx
            .update(|cx| {
                let entity: Entity<ReactiveView<NestedEffectsView>> = handle
                    .entity(cx)
                    .map_err(|err| format!("reading the root entity failed: {err}"))?;
                Ok(cx.observe(&entity, move |_entity, _cx| {
                    obs.set(obs.get() + 1);
                }))
            })
            .map_err(|err: String| err)?;

        let cleanups_before_dep = cleanups.get();
        state.change_dep(|dep| *dep = 1);
        if nested_runs.get() < 2 {
            return Err("the nested effect did not re-run on its dependency".to_string());
        }
        if cleanups.get() != cleanups_before_dep + 1 {
            return Err(format!(
                "the nested effect's cleanup must fire once when it re-runs: expected {}, got {}",
                cleanups_before_dep + 1,
                cleanups.get()
            ));
        }
        if notified.get() != 0 {
            return Err(format!(
                "the view must not be notified by its nested effect's dependency, but was notified {} time(s)",
                notified.get()
            ));
        }

        let cleanups_before_render = cleanups.get();
        let renders_before_render = render_count.get();
        state.change_label(|label| *label = "second".to_string());
        force_frame(cx, &any_handle)?;
        let renders_delta = render_count.get() - renders_before_render;
        if renders_delta < 1 {
            return Err("the view did not re-render on its own state change".to_string());
        }
        let cleanups_delta = cleanups.get() - cleanups_before_render;
        if cleanups_delta != renders_delta {
            return Err(format!(
                "each re-render must dispose the replaced effect and fire its cleanup once: {} cleanup fire(s) for {} render(s)",
                cleanups_delta, renders_delta
            ));
        }
        if body_cleanups.get() < 1 {
            return Err(
                "the render body's cleanup must fire when its effect is replaced".to_string(),
            );
        }

        let before = nested_runs.get();
        let cleanups_before = cleanups.get();
        state.change_dep(|dep| *dep = 2);
        if nested_runs.get() != before + 1 {
            return Err(format!(
                "the re-rendered body must replace its nested effect, not accumulate: expected {} run(s) after the dependency change, got {}",
                before + 1,
                nested_runs.get()
            ));
        }
        if cleanups.get() != cleanups_before + 1 {
            return Err(format!(
                "the fresh nested effect must run its own cleanup on re-run: expected {}, got {}",
                cleanups_before + 1,
                cleanups.get()
            ));
        }

        yield_to_platform(cx, Duration::from_millis(600)).await;
        close_and_quit(cx, &handle)
    })
}

#[test]
fn nested_effects_within_a_reactive_view() {
    common::run_gui_test(nested_effects_scenario);
}
