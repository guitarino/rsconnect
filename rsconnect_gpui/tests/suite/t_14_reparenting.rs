//! Reparenting a component between two providers of the same state type. Two
//! parents each mount their own counter instance; the child swaps from one to
//! the other, first through `ReactiveChild` embeddings and then through manual
//! `link_component` re-linking. In both shapes the child observes the new
//! provider's state, follows writes on the new channel, and ignores the old
//! one.

use crate::common;

use common::{ScenarioFuture, close_and_quit, force_frame, yield_to_platform};
use gpui::{
    AnyWindowHandle, AsyncApp, Context, Entity, Window, WindowOptions, div, prelude::*, rgb,
};
use rsconnect::ReactiveSetup;
use rsconnect_gpui::{
    ReactiveChild, ReactiveRender, ReactiveView, link_component, use_reactive_provider,
    use_reactive_state,
};
use rsconnect_macros::reactive;
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::Duration;

#[reactive(counter)]
struct Counter {
    count: i32,
}

#[reactive(placement)]
struct Placement {
    placed: bool,
}

struct ChildView {
    seen: Rc<RefCell<Option<i32>>>,
}

impl ReactiveRender for ChildView {
    fn render(
        &mut self,
        _window: &mut Window,
        cx: &mut Context<ReactiveView<Self>>,
    ) -> impl IntoElement {
        let count = use_reactive_state(|counter: &counter::Reactive| *counter.get_count(), cx);
        *self.seen.borrow_mut() = Some(count);
        div().text_color(rgb(0xe0e0e0))
    }
}

struct ParentView {
    counter_setup: ReactiveSetup<counter::Reactive>,
    placement: placement::Reactive,
    child: Entity<ReactiveView<ChildView>>,
    counter_mounted: Rc<RefCell<Option<counter::Reactive>>>,
    wrap: bool,
}

impl ParentView {
    /// Each parent owns its counter setup and builds it here, on the entity's
    /// construction path, outside any tracking context. The run counter and
    /// the mounted slot are observation handles; the shared child arrives from
    /// outside because it belongs to neither parent, which is the point of
    /// the test.
    fn new(
        initial_count: i32,
        runs: Rc<Cell<usize>>,
        placement: placement::Reactive,
        child: Entity<ReactiveView<ChildView>>,
        counter_mounted: Rc<RefCell<Option<counter::Reactive>>>,
        wrap: bool,
    ) -> Self {
        let counter_setup = ReactiveSetup::new(move || {
            runs.set(runs.get() + 1);
            counter::Reactive::new(Counter {
                count: initial_count,
            })
        });
        ParentView {
            counter_setup,
            placement,
            child,
            counter_mounted,
            wrap,
        }
    }
}

impl ReactiveRender for ParentView {
    fn render(
        &mut self,
        _window: &mut Window,
        cx: &mut Context<ReactiveView<Self>>,
    ) -> impl IntoElement {
        let counter = use_reactive_provider(&self.counter_setup, cx);
        if self.counter_mounted.borrow().is_none() {
            *self.counter_mounted.borrow_mut() = Some(counter.clone());
        }
        let base = div()
            .text_color(rgb(0xe0e0e0))
            .child(format!("Count: {}", *counter.get_count()));
        if !*self.placement.get_placed() {
            return base;
        }
        if self.wrap {
            base.child(ReactiveChild::new(self.child.clone()))
        } else {
            base.child(self.child.clone())
        }
    }
}

struct Host {
    a: Entity<ReactiveView<ParentView>>,
    b: Entity<ReactiveView<ParentView>>,
}

impl ReactiveRender for Host {
    fn render(
        &mut self,
        _window: &mut Window,
        _cx: &mut Context<ReactiveView<Self>>,
    ) -> impl IntoElement {
        div()
            .size_full()
            .bg(rgb(0x1e1e1e))
            .text_color(rgb(0xe0e0e0))
            .child(self.a.clone())
            .child(self.b.clone())
    }
}

fn reactive_child_reparenting(cx: &mut AsyncApp) -> ScenarioFuture<'_> {
    Box::pin(async move {
        let baseline = rsconnect::count();
        let seen = Rc::new(RefCell::new(None));
        let mut a_placed = placement::Reactive::new(Placement { placed: true });
        let mut b_placed = placement::Reactive::new(Placement { placed: false });
        let a_runs = Rc::new(Cell::new(0usize));
        let b_runs = Rc::new(Cell::new(0usize));
        let a_mounted = Rc::new(RefCell::new(None));
        let b_mounted = Rc::new(RefCell::new(None));

        let opening = cx.open_window(WindowOptions::default(), {
            let a_runs = Rc::clone(&a_runs);
            let b_runs = Rc::clone(&b_runs);
            let a_placed = a_placed.clone();
            let b_placed = b_placed.clone();
            let a_mounted = Rc::clone(&a_mounted);
            let b_mounted = Rc::clone(&b_mounted);
            let seen = Rc::clone(&seen);
            move |_window, ctx| {
                let child = ctx.new(|_| {
                    ReactiveView::new(ChildView {
                        seen: Rc::clone(&seen),
                    })
                });
                let a = ctx.new(|_| {
                    ReactiveView::new(ParentView::new(
                        100,
                        a_runs,
                        a_placed,
                        child.clone(),
                        Rc::clone(&a_mounted),
                        true,
                    ))
                });
                let b = ctx.new(|_| {
                    ReactiveView::new(ParentView::new(
                        200,
                        b_runs,
                        b_placed,
                        child,
                        Rc::clone(&b_mounted),
                        true,
                    ))
                });
                ctx.new(|_| ReactiveView::new(Host { a, b }))
            }
        });
        let handle = opening
            .await
            .map_err(|err| format!("opening the window failed: {err}"))?;
        let any_handle = AnyWindowHandle::from(handle);

        yield_to_platform(cx, Duration::from_millis(600)).await;
        force_frame(cx, &any_handle)?;

        if *seen.borrow() != Some(100) {
            return Err(format!(
                "the child must read A's state while embedded in A, saw {:?}",
                seen.borrow()
            ));
        }
        if a_runs.get() != 1 || b_runs.get() != 1 {
            return Err(format!(
                "each parent must mount its own instance once: a ran {} b ran {}",
                a_runs.get(),
                b_runs.get()
            ));
        }

        // The swap: A stops embedding the child, B starts. The edge replaces
        // itself during B's render, before the child renders under it.
        a_placed.change_placed(|placed| *placed = false);
        b_placed.change_placed(|placed| *placed = true);
        force_frame(cx, &any_handle)?;
        if *seen.borrow() != Some(200) {
            return Err(format!(
                "after the swap the child must read B's state, saw {:?}",
                seen.borrow()
            ));
        }

        // The child follows the new channel now.
        let mut b_counter = b_mounted
            .borrow()
            .clone()
            .ok_or_else(|| "B never stored its mounted counter".to_string())?;
        b_counter.change_count(|count| *count = 201);
        force_frame(cx, &any_handle)?;
        if *seen.borrow() != Some(201) {
            return Err(format!(
                "the child must follow a write on its new provider, saw {:?}",
                seen.borrow()
            ));
        }

        // And the old channel is dead for it: A's write changes nothing the
        // child reads.
        let mut a_counter = a_mounted
            .borrow()
            .clone()
            .ok_or_else(|| "A never stored its mounted counter".to_string())?;
        a_counter.change_count(|count| *count = 999);
        force_frame(cx, &any_handle)?;
        if *seen.borrow() != Some(201) {
            return Err(format!(
                "the child must not follow a write on its old provider, saw {:?}",
                seen.borrow()
            ));
        }

        yield_to_platform(cx, Duration::from_millis(600)).await;
        close_and_quit(cx, &handle)?;
        // View-local placement state must be dropped before the baseline
        // check; the mounted counters are already disposed by their release.
        drop(a_placed);
        drop(b_placed);

        let after = rsconnect::count();
        if after != baseline {
            return Err(format!(
                "graph did not return to baseline after release: \
                 baseline {baseline:?}, after {after:?}"
            ));
        }
        Ok(())
    })
}

#[test]
fn reactive_child_reparenting_swaps_the_provided_state() {
    common::run_gui_test(reactive_child_reparenting);
}

fn link_component_reparenting(cx: &mut AsyncApp) -> ScenarioFuture<'_> {
    Box::pin(async move {
        let baseline = rsconnect::count();
        let seen = Rc::new(RefCell::new(None));
        let mut a_placed = placement::Reactive::new(Placement { placed: true });
        let mut b_placed = placement::Reactive::new(Placement { placed: false });
        let a_runs = Rc::new(Cell::new(0usize));
        let b_runs = Rc::new(Cell::new(0usize));
        let a_mounted = Rc::new(RefCell::new(None));
        let b_mounted = Rc::new(RefCell::new(None));
        let child_slot: Rc<RefCell<Option<Entity<ReactiveView<ChildView>>>>> =
            Rc::new(RefCell::new(None));
        let b_slot: Rc<RefCell<Option<Entity<ReactiveView<ParentView>>>>> =
            Rc::new(RefCell::new(None));

        let opening = cx.open_window(WindowOptions::default(), {
            let a_runs = Rc::clone(&a_runs);
            let b_runs = Rc::clone(&b_runs);
            let a_placed = a_placed.clone();
            let b_placed = b_placed.clone();
            let a_mounted = Rc::clone(&a_mounted);
            let b_mounted = Rc::clone(&b_mounted);
            let seen = Rc::clone(&seen);
            let child_slot = Rc::clone(&child_slot);
            let b_slot = Rc::clone(&b_slot);
            move |_window, ctx| {
                let child = ctx.new(|_| {
                    ReactiveView::new(ChildView {
                        seen: Rc::clone(&seen),
                    })
                });
                *child_slot.borrow_mut() = Some(child.clone());
                let a = ctx.new(|_| {
                    ReactiveView::new(ParentView::new(
                        100,
                        a_runs,
                        a_placed,
                        child.clone(),
                        Rc::clone(&a_mounted),
                        false,
                    ))
                });
                // The bare embedding records nothing, so the hierarchy is
                // declared by hand.
                link_component(&child, &a);
                let b = ctx.new(|_| {
                    ReactiveView::new(ParentView::new(
                        200,
                        b_runs,
                        b_placed,
                        child,
                        Rc::clone(&b_mounted),
                        false,
                    ))
                });
                *b_slot.borrow_mut() = Some(b.clone());
                ctx.new(|_| ReactiveView::new(Host { a, b }))
            }
        });
        let handle = opening
            .await
            .map_err(|err| format!("opening the window failed: {err}"))?;
        let any_handle = AnyWindowHandle::from(handle);

        yield_to_platform(cx, Duration::from_millis(600)).await;
        force_frame(cx, &any_handle)?;

        if *seen.borrow() != Some(100) {
            return Err(format!(
                "the child must read A's state while linked to A, saw {:?}",
                seen.borrow()
            ));
        }
        if a_runs.get() != 1 || b_runs.get() != 1 {
            return Err(format!(
                "each parent must mount its own instance once: a ran {} b ran {}",
                a_runs.get(),
                b_runs.get()
            ));
        }

        // The swap: move the embedding and re-link. Linking again re-parents.
        // The handles are consumed here and dropped right after, so nothing
        // outlives the window and holds an entity past its release.
        {
            let child = child_slot
                .borrow_mut()
                .take()
                .ok_or_else(|| "the child handle was never stored".to_string())?;
            let b = b_slot
                .borrow_mut()
                .take()
                .ok_or_else(|| "B's handle was never stored".to_string())?;
            a_placed.change_placed(|placed| *placed = false);
            b_placed.change_placed(|placed| *placed = true);
            link_component(&child, &b);
        }
        force_frame(cx, &any_handle)?;
        if *seen.borrow() != Some(200) {
            return Err(format!(
                "after the re-link the child must read B's state, saw {:?}",
                seen.borrow()
            ));
        }

        let mut b_counter = b_mounted
            .borrow()
            .clone()
            .ok_or_else(|| "B never stored its mounted counter".to_string())?;
        b_counter.change_count(|count| *count = 201);
        force_frame(cx, &any_handle)?;
        if *seen.borrow() != Some(201) {
            return Err(format!(
                "the child must follow a write on its new provider, saw {:?}",
                seen.borrow()
            ));
        }

        let mut a_counter = a_mounted
            .borrow()
            .clone()
            .ok_or_else(|| "A never stored its mounted counter".to_string())?;
        a_counter.change_count(|count| *count = 999);
        force_frame(cx, &any_handle)?;
        if *seen.borrow() != Some(201) {
            return Err(format!(
                "the child must not follow a write on its old provider, saw {:?}",
                seen.borrow()
            ));
        }

        yield_to_platform(cx, Duration::from_millis(600)).await;
        close_and_quit(cx, &handle)?;
        drop(a_placed);
        drop(b_placed);

        let after = rsconnect::count();
        if after != baseline {
            return Err(format!(
                "graph did not return to baseline after release: \
                 baseline {baseline:?}, after {after:?}"
            ));
        }
        Ok(())
    })
}

#[test]
fn link_component_reparenting_swaps_the_provided_state() {
    common::run_gui_test(link_component_reparenting);
}
