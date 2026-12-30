//! A view that creates its own `ReactiveSetup` and mounts it inside its
//! construction closure: the state renders, a write through it re-renders the
//! view, and releasing the view disposes the mount scope so the graph returns
//! to baseline. The scenario keeps a clone of the mounted handle alive across
//! the release: a reactive struct would otherwise dispose its own graph when
//! the view's last handle drops, so only the mount scope's disposal can bring
//! the graph back to baseline, and that is what proves the tie-in fired.

use crate::common;

use common::{ScenarioFuture, close_and_quit, force_frame, yield_to_platform};
use gpui::{AnyWindowHandle, AsyncApp, Context, Window, WindowOptions, div, prelude::*, rgb};
use rsconnect::ReactiveSetup;
use rsconnect_gpui::{ReactiveRender, ReactiveView, use_reactive_provider};
use rsconnect_macros::reactive;
use std::{cell::Cell, rc::Rc, time::Duration};

#[reactive(counter)]
struct Counter {
    count: i32,
}

struct SetupCounter {
    counter: counter::Reactive,
    render_count: Rc<Cell<usize>>,
}

impl SetupCounter {
    /// The view creates its own reactive state and mounts it inside its
    /// construction closure: the setup records the ambient root scope here,
    /// outside any tracking context, and the mount's disposal is armed on
    /// this entity.
    fn new(cx: &mut Context<ReactiveView<Self>>, render_count: Rc<Cell<usize>>) -> Self {
        let setup = ReactiveSetup::new(|| counter::Reactive::new(Counter { count: 0 }));
        Self {
            counter: use_reactive_provider(&setup, cx),
            render_count,
        }
    }
}

impl ReactiveRender for SetupCounter {
    fn render(
        &mut self,
        _window: &mut Window,
        _cx: &mut Context<ReactiveView<Self>>,
    ) -> impl IntoElement {
        // The tracked read subscribes the view to the mounted state.
        let count = *self.counter.get_count();
        self.render_count.set(self.render_count.get() + 1);

        div()
            .size_full()
            .bg(rgb(0x1e1e1e))
            .text_color(rgb(0xe0e0e0))
            .child(format!("Count: {count}"))
    }
}

fn reactive_setup_scenario(cx: &mut AsyncApp) -> ScenarioFuture<'_> {
    Box::pin(async move {
        let baseline = rsconnect::count();

        let render_count = Rc::new(Cell::new(0usize));

        let opening = cx.open_window(WindowOptions::default(), {
            let render_count = Rc::clone(&render_count);
            move |_window, ctx| ctx.new(|cx| ReactiveView::new(SetupCounter::new(cx, render_count)))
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

        let during = rsconnect::count();
        if during <= baseline {
            return Err(format!(
                "expected the graph to grow with the mounted state, but it stayed at {baseline:?}"
            ));
        }

        // Write through the mounted state and keep a clone of the handle:
        // after the release, the clone must not be able to keep the graph
        // alive.
        let mut counter = cx
            .update(|cx| handle.read(cx).map(|view| view.counter.clone()).ok())
            .ok_or_else(|| "no root view to read from".to_string())?;
        counter.change_count(|count| *count = 5);

        force_frame(cx, &any_handle)?;
        if render_count.get() < 2 {
            return Err("the write did not render into a new frame".to_string());
        }
        if *counter.get_count() != 5 {
            return Err(format!(
                "expected count 5 after the write, got {}",
                *counter.get_count()
            ));
        }

        yield_to_platform(cx, Duration::from_millis(600)).await;
        close_and_quit(cx, &handle)?;

        // `counter` is still alive here, so the graph is back to baseline
        // only because the mount scope disposed at release.
        let after = rsconnect::count();
        if after != baseline {
            return Err(format!(
                "graph did not return to baseline after the view was released: \
                 baseline {baseline:?}, after {after:?}"
            ));
        }

        Ok(())
    })
}

#[test]
fn mounted_setup_state_renders_and_disposes_with_the_view() {
    common::run_gui_test(reactive_setup_scenario);
}
