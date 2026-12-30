//! One provider entity mounting two different reactive states: both reach the
//! same consumer, each write re-renders it through its own channel while the
//! other stays untouched, the provider's own re-renders never re-run a factory,
//! and both mount scopes dispose at release so the graph returns to baseline.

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

struct ConsumerView {
    count_seen: Rc<RefCell<Option<i32>>>,
    color_seen: Rc<RefCell<Option<String>>>,
    render_count: Rc<Cell<usize>>,
}

impl ReactiveRender for ConsumerView {
    fn render(
        &mut self,
        _window: &mut Window,
        cx: &mut Context<ReactiveView<Self>>,
    ) -> impl IntoElement {
        let count = use_reactive_state(|counter: &counter::Reactive| *counter.get_count(), cx);
        let color = use_reactive_state(|theme: &theme::Reactive| theme.get_color().to_string(), cx);
        *self.count_seen.borrow_mut() = Some(count);
        *self.color_seen.borrow_mut() = Some(color);
        self.render_count.set(self.render_count.get() + 1);
        div().text_color(rgb(0xe0e0e0))
    }
}

struct ProviderView {
    counter_setup: ReactiveSetup<counter::Reactive>,
    theme_setup: ReactiveSetup<theme::Reactive>,
    consumer: Entity<ReactiveView<ConsumerView>>,
    counter_mounted: Rc<RefCell<Option<counter::Reactive>>>,
    theme_mounted: Rc<RefCell<Option<theme::Reactive>>>,
}

impl ReactiveRender for ProviderView {
    fn render(
        &mut self,
        _window: &mut Window,
        cx: &mut Context<ReactiveView<Self>>,
    ) -> impl IntoElement {
        let counter = use_reactive_provider(&self.counter_setup, cx);
        let theme = use_reactive_provider(&self.theme_setup, cx);
        if self.counter_mounted.borrow().is_none() {
            *self.counter_mounted.borrow_mut() = Some(counter.clone());
        }
        if self.theme_mounted.borrow().is_none() {
            *self.theme_mounted.borrow_mut() = Some(theme.clone());
        }
        // Reading the mounted counter subscribes the provider to it, so every
        // counter write re-renders the provider and exercises the cache-hit
        // path of both providers on each of its renders.
        div()
            .size_full()
            .bg(rgb(0x1e1e1e))
            .text_color(rgb(0xe0e0e0))
            .child(format!("Count: {}", *counter.get_count()))
            .child(self.consumer.clone())
    }
}

fn one_provider_two_states_scenario(cx: &mut AsyncApp) -> ScenarioFuture<'_> {
    Box::pin(async move {
        let baseline = rsconnect::count();
        let counter_runs = Rc::new(Cell::new(0usize));
        let theme_runs = Rc::new(Cell::new(0usize));
        let counter_mounted = Rc::new(RefCell::new(None));
        let theme_mounted = Rc::new(RefCell::new(None));
        let count_seen = Rc::new(RefCell::new(None));
        let color_seen = Rc::new(RefCell::new(None));
        let consumer_renders = Rc::new(Cell::new(0usize));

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
            let consumer_renders = Rc::clone(&consumer_renders);
            move |_window, ctx| {
                let consumer = ctx.new(|_| {
                    ReactiveView::new(ConsumerView {
                        count_seen,
                        color_seen,
                        render_count: consumer_renders,
                    })
                });
                let provider = ctx.new(|_| {
                    ReactiveView::new(ProviderView {
                        counter_setup: counter_setup.clone(),
                        theme_setup: theme_setup.clone(),
                        consumer: consumer.clone(),
                        counter_mounted,
                        theme_mounted,
                    })
                });
                link_component(&consumer, &provider);
                provider
            }
        });
        let handle = opening
            .await
            .map_err(|err| format!("opening the window failed: {err}"))?;
        let any_handle = AnyWindowHandle::from(handle);

        yield_to_platform(cx, Duration::from_millis(600)).await;
        force_frame(cx, &any_handle)?;

        if consumer_renders.get() < 1 {
            return Err("the consumer view never rendered".to_string());
        }
        if *count_seen.borrow() != Some(0) {
            return Err(format!(
                "the consumer must read the counter's initial state, saw {:?}",
                count_seen.borrow()
            ));
        }
        match color_seen.borrow().clone() {
            Some(color) if color == "red" => {}
            other => {
                return Err(format!(
                    "the consumer must read the theme's initial state in the same render, got {other:?}"
                ));
            }
        }
        if counter_runs.get() != 1 || theme_runs.get() != 1 {
            return Err(format!(
                "each factory must run once per provider and type, counter ran {} theme ran {}",
                counter_runs.get(),
                theme_runs.get()
            ));
        }

        // Write the counter: the provider re-renders and the consumer re-renders
        // through their own channel, and the theme read stays untouched.
        let mut counter = counter_mounted
            .borrow()
            .clone()
            .ok_or_else(|| "the provider never stored the mounted counter".to_string())?;
        counter.change_count(|count| *count = 7);

        force_frame(cx, &any_handle)?;
        if consumer_renders.get() < 2 {
            return Err("the write to the counter did not re-render the consumer".to_string());
        }
        if *count_seen.borrow() != Some(7) {
            return Err(format!(
                "the consumer must read the written counter, saw {:?}",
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

        let mut theme = theme_mounted
            .borrow()
            .clone()
            .ok_or_else(|| "the provider never stored the mounted theme".to_string())?;
        theme.change_color(|color| *color = "blue");

        force_frame(cx, &any_handle)?;
        if consumer_renders.get() < 3 {
            return Err("the write to the theme did not re-render the consumer".to_string());
        }
        match color_seen.borrow().clone() {
            Some(color) if color == "blue" => {}
            other => {
                return Err(format!(
                    "the consumer must read the written theme, got {other:?}"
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
fn one_provider_two_states_reach_one_consumer() {
    common::run_gui_test(one_provider_two_states_scenario);
}
