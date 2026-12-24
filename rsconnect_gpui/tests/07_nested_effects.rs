mod common;

use common::{ScenarioFuture, close_and_quit, force_frame, yield_to_platform};
use gpui::{AnyWindowHandle, AsyncApp, Context, Entity, Window, WindowOptions, div, prelude::*};
use rsconnect::effect;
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
    render_count: Rc<Cell<usize>>,
}

impl ReactiveRender for NestedEffectsView {
    fn render(
        &mut self,
        _window: &mut Window,
        _cx: &mut Context<ReactiveView<Self>>,
    ) -> impl IntoElement {
        self.render_count.set(self.render_count.get() + 1);

        // The documented opt-out: a nested effect created in the body tracks
        // its own dependencies and re-runs without re-rendering the view.
        let runs = Rc::clone(&self.nested_runs);
        let state = self.state.clone();
        effect(move || {
            runs.set(runs.get() + 1);
            state.get_dep();
        });

        div().child(self.state.get_label().to_string())
    }
}

fn nested_effects_scenario(cx: &mut AsyncApp) -> ScenarioFuture<'_> {
    Box::pin(async move {
        let mut state = nested_state::Reactive::new(NestedState {
            dep: 0,
            label: "first".to_string(),
        });
        let nested_runs = Rc::new(Cell::new(0usize));
        let render_count = Rc::new(Cell::new(0usize));

        let state_for_view = state.clone();
        let nr = Rc::clone(&nested_runs);
        let rc = Rc::clone(&render_count);
        let opening = cx.open_window(WindowOptions::default(), move |_window, ctx| {
            ctx.new(|_| {
                ReactiveView::new(NestedEffectsView {
                    state: state_for_view,
                    nested_runs: nr,
                    render_count: rc,
                })
            })
        });
        let handle = opening
            .await
            .map_err(|err| format!("opening the window failed: {err}"))?;
        let any_handle = AnyWindowHandle::from(handle);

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

        // Changing the nested effect's dependency re-runs it...
        state.change_dep(|dep| *dep = 1);
        if nested_runs.get() < 2 {
            return Err("the nested effect did not re-run on its dependency".to_string());
        }
        // ...without notifying or re-rendering the view, which never reads it.
        if notified.get() != 0 {
            return Err(format!(
                "the view must not be notified by its nested effect's dependency, but was notified {} time(s)",
                notified.get()
            ));
        }

        // Changing a value the view itself reads re-renders it, and the body
        // creates the nested effect again. The fresh effect must replace the
        // old one rather than accumulate: one more dependency change then adds
        // exactly one run.
        state.change_label(|label| *label = "second".to_string());
        force_frame(cx, &any_handle)?;
        if render_count.get() < 2 {
            return Err("the view did not re-render on its own state change".to_string());
        }

        let before = nested_runs.get();
        state.change_dep(|dep| *dep = 2);
        if nested_runs.get() != before + 1 {
            return Err(format!(
                "the re-rendered body must replace its nested effect, not accumulate: expected {} run(s) after the dependency change, got {}",
                before + 1,
                nested_runs.get()
            ));
        }

        yield_to_platform(cx, Duration::from_millis(300)).await;
        close_and_quit(cx, &handle)
    })
}

#[test]
fn nested_effects_within_a_reactive_view() {
    common::run_gui_test(nested_effects_scenario);
}
