use crate::common;

use common::{ScenarioFuture, close_and_quit, force_frame, yield_to_platform};
use gpui::{AnyWindowHandle, AsyncApp, Context, Window, WindowOptions, div, prelude::*, rgb};
use rsconnect_gpui::{ReactiveRender, ReactiveView};
use rsconnect_macros::reactive;
use std::cell::Cell;
use std::rc::Rc;
use std::time::Duration;

#[reactive(note)]
struct Note {
    text: String,
}

struct NoteView {
    note: note::Reactive,
    render_count: Rc<Cell<usize>>,
}

impl ReactiveRender for NoteView {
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
            .child(format!("Note: {}", *self.note.get_text()))
    }
}

fn lifecycle_scenario(cx: &mut AsyncApp) -> ScenarioFuture<'_> {
    Box::pin(async move {
        let baseline = rsconnect::count();

        let render_count = Rc::new(Cell::new(0usize));
        let view_render_count = Rc::clone(&render_count);
        let opening = cx.open_window(WindowOptions::default(), move |_window, ctx| {
            ctx.new(|_| {
                ReactiveView::new(NoteView {
                    note: note::Reactive::new(Note {
                        text: "hello".to_string(),
                    }),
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
            return Err("note view was never rendered".to_string());
        }

        let during = rsconnect::count();
        if during == baseline {
            return Err(format!(
                "expected the graph to grow while the reactive view is alive, \
                 but it stayed at {baseline:?}"
            ));
        }

        yield_to_platform(cx, Duration::from_millis(600)).await;

        close_and_quit(cx, &handle)?;

        cx.update(|cx| {
            let _ = cx;
        });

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
fn reactive_view_disposal_returns_graph_to_baseline() {
    common::run_gui_test(lifecycle_scenario);
}
