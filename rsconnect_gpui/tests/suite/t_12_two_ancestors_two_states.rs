//! Two reactive states mounted at two different ancestors reach the same
//! child: the leaf reads one state from each provider in a single render,
//! each write re-renders it through its own channel while leaving the other
//! untouched, both factories run once per provider, and the graph returns to
//! baseline after the entities release.

use crate::common;

use common::{ScenarioFuture, close_and_quit, force_frame, yield_to_platform};
use gpui::{
    AnyWindowHandle, AsyncApp, Context, Entity, Window, WindowOptions, div, prelude::*, rgb,
};
use rsconnect::ReactiveSetup;
use rsconnect_gpui::{
    ReactiveRender, ReactiveView, link_component, use_reactive_provider, use_reactive_state,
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
    leaf: Entity<ReactiveView<LeafView>>,
    mounted: Rc<RefCell<Option<theme::Reactive>>>,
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
    middle: Entity<ReactiveView<MiddleView>>,
    mounted: Rc<RefCell<Option<counter::Reactive>>>,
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

fn two_ancestors_two_states_scenario(cx: &mut AsyncApp) -> ScenarioFuture<'_> {
    Box::pin(async move {
        let baseline = rsconnect::count();
        let counter_runs = Rc::new(Cell::new(0usize));
        let theme_runs = Rc::new(Cell::new(0usize));
        let counter_mounted = Rc::new(RefCell::new(None));
        let theme_mounted = Rc::new(RefCell::new(None));
        let count_seen = Rc::new(RefCell::new(None));
        let color_seen = Rc::new(RefCell::new(None));
        let leaf_renders = Rc::new(Cell::new(0usize));

        let counter_setup = ReactiveSetup::new({
            let counter_runs = Rc::clone(&counter_runs);
            move || {
                counter_runs.set(counter_runs.get() + 1);
                counter::Reactive::new(Counter { count: 0 })
            }
        });
        let theme_setup = ReactiveSetup::new({
            let theme_runs = Rc::clone(&theme_runs);
            move || {
                theme_runs.set(theme_runs.get() + 1);
                theme::Reactive::new(ThemeState { color: "red" })
            }
        });

        let opening = cx.open_window(WindowOptions::default(), {
            let counter_mounted = Rc::clone(&counter_mounted);
            let theme_mounted = Rc::clone(&theme_mounted);
            let count_seen = Rc::clone(&count_seen);
            let color_seen = Rc::clone(&color_seen);
            let leaf_renders = Rc::clone(&leaf_renders);
            move |_window, ctx| {
                let leaf = ctx.new(|_| {
                    ReactiveView::new(LeafView {
                        count_seen,
                        color_seen,
                        render_count: leaf_renders,
                    })
                });
                let middle = ctx.new(|_| {
                    ReactiveView::new(MiddleView {
                        setup: theme_setup.clone(),
                        leaf: leaf.clone(),
                        mounted: theme_mounted,
                    })
                });
                let outer = ctx.new(|_| {
                    ReactiveView::new(OuterView {
                        setup: counter_setup.clone(),
                        middle: middle.clone(),
                        mounted: counter_mounted,
                    })
                });
                // Declare the hierarchy: the leaf renders inside the middle,
                // which renders inside the outer. The counter lives at the
                // outer, so the leaf's lookup walks past the middle to find it.
                link_component(&leaf, &middle);
                link_component(&middle, &outer);
                outer
            }
        });
        let handle = opening
            .await
            .map_err(|err| format!("opening the window failed: {err}"))?;
        let any_handle = AnyWindowHandle::from(handle);

        yield_to_platform(cx, Duration::from_millis(600)).await;
        force_frame(cx, &any_handle)?;

        if leaf_renders.get() < 1 {
            return Err("the leaf view never rendered".to_string());
        }
        if *count_seen.borrow() != Some(0) {
            return Err(format!(
                "the leaf must read the counter's initial state, saw {:?}",
                count_seen.borrow()
            ));
        }
        match color_seen.borrow().clone() {
            Some(color) if color == "red" => {}
            other => {
                return Err(format!(
                    "the leaf must read the theme's initial state in the same render, got {other:?}"
                ));
            }
        }
        if counter_runs.get() != 1 || theme_runs.get() != 1 {
            return Err(format!(
                "each factory must run once per provider, counter ran {} theme ran {}",
                counter_runs.get(),
                theme_runs.get()
            ));
        }

        // Write the farther ancestor's state: the leaf must re-render through
        // its own channel, and the theme read must be untouched.
        let mut counter = counter_mounted
            .borrow()
            .clone()
            .ok_or_else(|| "the outer never stored the mounted counter".to_string())?;
        counter.change_count(|count| *count = 7);

        force_frame(cx, &any_handle)?;
        if leaf_renders.get() < 2 {
            return Err("the write to the outer's counter did not re-render the leaf".to_string());
        }
        if *count_seen.borrow() != Some(7) {
            return Err(format!(
                "the leaf must read the written counter, saw {:?}",
                count_seen.borrow()
            ));
        }
        match color_seen.borrow().clone() {
            Some(color) if color == "red" => {}
            other => {
                return Err(format!(
                    "the counter write must leave the theme state untouched, got {other:?}"
                ));
            }
        }

        // Write the middle's state: the same contract in the other direction.
        let mut theme = theme_mounted
            .borrow()
            .clone()
            .ok_or_else(|| "the middle never stored the mounted theme".to_string())?;
        theme.change_color(|color| *color = "blue");

        force_frame(cx, &any_handle)?;
        if leaf_renders.get() < 3 {
            return Err("the write to the middle's theme did not re-render the leaf".to_string());
        }
        match color_seen.borrow().clone() {
            Some(color) if color == "blue" => {}
            other => {
                return Err(format!(
                    "the leaf must read the written theme, got {other:?}"
                ));
            }
        }
        if *count_seen.borrow() != Some(7) {
            return Err(format!(
                "the theme write must leave the counter state untouched, saw {:?}",
                count_seen.borrow()
            ));
        }
        if counter_runs.get() != 1 || theme_runs.get() != 1 {
            return Err(format!(
                "factories must not re-run across renders, counter ran {} theme ran {}",
                counter_runs.get(),
                theme_runs.get()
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
fn two_ancestors_two_states_reach_one_child() {
    common::run_gui_test(two_ancestors_two_states_scenario);
}
