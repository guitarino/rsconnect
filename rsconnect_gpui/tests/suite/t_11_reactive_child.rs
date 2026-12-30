//! A three-entity tree where every parent creates its own reactive state and
//! its own child inside its construction closure, and every child is embedded
//! as a `ReactiveChild`: the hierarchy records itself during renders with no
//! `link_component` call, the leaf consumes both ancestors' states on its
//! first render, each write re-renders it through its own channel, both
//! factories run once, and the graph returns to baseline after the entities
//! release.

use crate::common;

use common::{ScenarioFuture, close_and_quit, force_frame, yield_to_platform};
use gpui::{
    AnyWindowHandle, AsyncApp, Context, IntoElement, Window, WindowOptions, div, prelude::*, rgb,
};
use rsconnect::ReactiveSetup;
use rsconnect_gpui::{
    ReactiveChild, ReactiveRender, ReactiveView, use_reactive_provider, use_reactive_state,
};
use rsconnect_macros::reactive;
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::Duration;

#[reactive(counter)]
struct Counter {
    count: i32,
}

#[reactive(theme)]
struct ThemeState {
    color: &'static str,
}

/// The handles the scenario observes after the frames run.
struct TestState {
    counter_runs: Rc<Cell<usize>>,
    theme_runs: Rc<Cell<usize>>,
    counter_mounted: Rc<RefCell<Option<counter::Reactive>>>,
    theme_mounted: Rc<RefCell<Option<theme::Reactive>>>,
    count_seen: Rc<RefCell<Option<i32>>>,
    color_seen: Rc<RefCell<Option<String>>>,
    leaf_renders: Rc<Cell<usize>>,
}

struct LeafView {
    count_seen: Rc<RefCell<Option<i32>>>,
    color_seen: Rc<RefCell<Option<String>>>,
    render_count: Rc<Cell<usize>>,
}

impl ReactiveRender for LeafView {
    fn render(
        &mut self,
        _window: &mut Window,
        cx: &mut Context<ReactiveView<Self>>,
    ) -> impl IntoElement {
        let count = use_reactive_state(|counter: &counter::Reactive| *counter.get_count(), cx);
        let color = use_reactive_state(|theme: &theme::Reactive| theme.get_color().to_string(), cx);
        *self.count_seen.borrow_mut() = Some(count);
        *self.color_seen.borrow_mut() = Some(color.clone());
        self.render_count.set(self.render_count.get() + 1);
        div()
            .text_color(rgb(0xe0e0e0))
            .child(format!("leaf sees count {count}, color {color}"))
    }
}

struct MiddleView {
    setup: ReactiveSetup<theme::Reactive>,
    leaf: ReactiveChild<LeafView>,
    mounted: Rc<RefCell<Option<theme::Reactive>>>,
}

impl MiddleView {
    /// The middle creates its own leaf and its own theme state, both inside
    /// its construction closure.
    fn new(cx: &mut Context<ReactiveView<Self>>, state: &TestState) -> Self {
        let leaf = cx.new(|_| {
            ReactiveView::new(LeafView {
                count_seen: Rc::clone(&state.count_seen),
                color_seen: Rc::clone(&state.color_seen),
                render_count: Rc::clone(&state.leaf_renders),
            })
        });
        let setup = ReactiveSetup::new({
            let theme_runs = Rc::clone(&state.theme_runs);
            move || {
                theme_runs.set(theme_runs.get() + 1);
                theme::Reactive::new(ThemeState { color: "red" })
            }
        });
        Self {
            setup,
            leaf: ReactiveChild::new(leaf),
            mounted: Rc::clone(&state.theme_mounted),
        }
    }
}

impl ReactiveRender for MiddleView {
    fn render(
        &mut self,
        _window: &mut Window,
        cx: &mut Context<ReactiveView<Self>>,
    ) -> impl IntoElement {
        let theme = use_reactive_provider(&self.setup, cx);
        if self.mounted.borrow().is_none() {
            *self.mounted.borrow_mut() = Some(theme.clone());
        }
        div().text_color(rgb(0xe0e0e0)).child(self.leaf.clone())
    }
}

struct OuterView {
    setup: ReactiveSetup<counter::Reactive>,
    middle: ReactiveChild<MiddleView>,
    mounted: Rc<RefCell<Option<counter::Reactive>>>,
}

impl OuterView {
    /// The outer creates its counter state and its middle (which creates the
    /// leaf and its own state) inside its own construction closure: creation
    /// flows down the component tree.
    fn new(cx: &mut Context<ReactiveView<Self>>, state: &TestState) -> Self {
        let middle = cx.new(|cx| ReactiveView::new(MiddleView::new(cx, state)));
        let setup = ReactiveSetup::new({
            let counter_runs = Rc::clone(&state.counter_runs);
            move || {
                counter_runs.set(counter_runs.get() + 1);
                counter::Reactive::new(Counter { count: 0 })
            }
        });
        Self {
            setup,
            middle: ReactiveChild::new(middle),
            mounted: Rc::clone(&state.counter_mounted),
        }
    }
}

impl ReactiveRender for OuterView {
    fn render(
        &mut self,
        _window: &mut Window,
        cx: &mut Context<ReactiveView<Self>>,
    ) -> impl IntoElement {
        let counter = use_reactive_provider(&self.setup, cx);
        if self.mounted.borrow().is_none() {
            *self.mounted.borrow_mut() = Some(counter.clone());
        }
        div()
            .size_full()
            .bg(rgb(0x1e1e1e))
            .text_color(rgb(0xe0e0e0))
            .child(self.middle.clone())
    }
}

fn reactive_child_scenario(cx: &mut AsyncApp) -> ScenarioFuture<'_> {
    Box::pin(async move {
        let baseline = rsconnect::count();
        let counter_runs = Rc::new(Cell::new(0usize));
        let theme_runs = Rc::new(Cell::new(0usize));
        let counter_mounted = Rc::new(RefCell::new(None));
        let theme_mounted = Rc::new(RefCell::new(None));
        let count_seen = Rc::new(RefCell::new(None));
        let color_seen = Rc::new(RefCell::new(None));
        let leaf_renders = Rc::new(Cell::new(0usize));

        let state = Rc::new(TestState {
            counter_runs,
            theme_runs,
            counter_mounted,
            theme_mounted,
            count_seen,
            color_seen,
            leaf_renders,
        });
        let opening = cx.open_window(WindowOptions::default(), {
            let state = Rc::clone(&state);
            move |_window, ctx| {
                // Each component builds its own state and children inside its
                // construction closure. No link_component calls: each edge
                // recorded itself while its parent rendered.
                ctx.new(|cx| ReactiveView::new(OuterView::new(cx, &state)))
            }
        });
        let handle = opening
            .await
            .map_err(|err| format!("opening the window failed: {err}"))?;
        let any_handle = AnyWindowHandle::from(handle);

        yield_to_platform(cx, Duration::from_millis(600)).await;
        force_frame(cx, &any_handle)?;

        if state.leaf_renders.get() < 1 {
            return Err("the leaf view never rendered".to_string());
        }
        if *state.count_seen.borrow() != Some(0) {
            return Err(format!(
                "the leaf must read the counter's initial state on its first render, saw {:?}",
                state.count_seen.borrow()
            ));
        }
        match state.color_seen.borrow().clone() {
            Some(color) if color == "red" => {}
            other => {
                return Err(format!(
                    "the leaf must read the theme's initial state in the same render, got {other:?}"
                ));
            }
        }
        if state.counter_runs.get() != 1 || state.theme_runs.get() != 1 {
            return Err(format!(
                "each factory must run once per provider, counter ran {} theme ran {}",
                state.counter_runs.get(),
                state.theme_runs.get()
            ));
        }

        // Write the farther ancestor's state: the leaf must re-render through
        // its own channel, and the theme read must be untouched.
        let mut counter = state
            .counter_mounted
            .borrow()
            .clone()
            .ok_or_else(|| "the outer never stored the mounted counter".to_string())?;
        counter.change_count(|count| *count = 7);

        force_frame(cx, &any_handle)?;
        if state.leaf_renders.get() < 2 {
            return Err("the write to the outer's counter did not re-render the leaf".to_string());
        }
        if *state.count_seen.borrow() != Some(7) {
            return Err(format!(
                "the leaf must read the written counter, saw {:?}",
                state.count_seen.borrow()
            ));
        }
        match state.color_seen.borrow().clone() {
            Some(color) if color == "red" => {}
            other => {
                return Err(format!(
                    "the counter write must leave the theme state untouched, got {other:?}"
                ));
            }
        }

        // Write the middle's state: the same contract in the other direction.
        let mut theme = state
            .theme_mounted
            .borrow()
            .clone()
            .ok_or_else(|| "the middle never stored the mounted theme".to_string())?;
        theme.change_color(|color| *color = "blue");

        force_frame(cx, &any_handle)?;
        if state.leaf_renders.get() < 3 {
            return Err("the write to the middle's theme did not re-render the leaf".to_string());
        }
        match state.color_seen.borrow().clone() {
            Some(color) if color == "blue" => {}
            other => {
                return Err(format!(
                    "the leaf must read the written theme, saw {other:?}"
                ));
            }
        }
        if *state.count_seen.borrow() != Some(7) {
            return Err(format!(
                "the theme write must leave the counter state untouched, saw {:?}",
                state.count_seen.borrow()
            ));
        }
        if state.counter_runs.get() != 1 || state.theme_runs.get() != 1 {
            return Err(format!(
                "factories must not re-run across renders, counter ran {} theme ran {}",
                state.counter_runs.get(),
                state.theme_runs.get()
            ));
        }

        yield_to_platform(cx, Duration::from_millis(600)).await;
        close_and_quit(cx, &handle)?;

        let after = rsconnect::count();
        if after != baseline {
            return Err(format!(
                "graph did not return to baseline after the views were released: \
                 baseline {baseline:?}, after {after:?}"
            ));
        }
        Ok(())
    })
}

#[test]
fn reactive_child_links_itself_during_render() {
    common::run_gui_test(reactive_child_scenario);
}
