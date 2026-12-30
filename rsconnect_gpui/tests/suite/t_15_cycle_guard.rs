//! The cycle guard keeps the hierarchy graph acyclic: embedding a component
//! inside one of its own descendants closes a loop, so the insertion is
//! rejected and the panic fires at the embedding site with both entity ids. A
//! parent renders a child; once a gate flips, the child embeds the parent back
//! and catches the panic where it fires. Without the guard an upward context
//! walk would spin forever on the closed loop.

use crate::common;

use common::{ScenarioFuture, close_and_quit, force_frame, yield_to_platform};
use gpui::{
    AnyWindowHandle, AsyncApp, Context, Entity, Window, WindowOptions, div, prelude::*, rgb,
};
use rsconnect_gpui::{ReactiveChild, ReactiveRender, ReactiveView};
use rsconnect_macros::reactive;
use std::cell::RefCell;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::rc::Rc;
use std::time::Duration;

#[reactive(cyc_gate)]
struct CycGate {
    embed: bool,
}

struct CycChild {
    gate: cyc_gate::Reactive,
    parent_slot: Rc<RefCell<Option<Entity<ReactiveView<CycParent>>>>>,
    panic_seen: Rc<RefCell<Option<String>>>,
}

impl ReactiveRender for CycChild {
    fn render(
        &mut self,
        _window: &mut Window,
        _cx: &mut Context<ReactiveView<Self>>,
    ) -> impl IntoElement {
        if *self.gate.get_embed()
            && let Some(parent) = self.parent_slot.borrow_mut().take()
        {
            // The parent already renders this child, so embedding it back
            // closes a loop. The guard panics at the embedding site; the
            // catch keeps gpui's dispatch intact and preserves the message.
            // Taking the handle empties the slot, so the child never holds a
            // strong reference that would outlive the window.
            let result = catch_unwind(AssertUnwindSafe(|| div().child(ReactiveChild::new(parent))));
            if let Err(payload) = result {
                *self.panic_seen.borrow_mut() = Some(
                    payload
                        .downcast_ref::<String>()
                        .cloned()
                        .unwrap_or_else(|| "panic payload was not a String".to_string()),
                );
            }
        }
        let mut status = format!("embed gate: {}", *self.gate.get_embed());
        if let Some(message) = self.panic_seen.borrow().clone() {
            status.push_str(&format!(" | cycle caught: {message}"));
        }
        div().text_color(rgb(0xe0e0e0)).child(status)
    }
}

struct CycParent {
    child: Entity<ReactiveView<CycChild>>,
}

impl ReactiveRender for CycParent {
    fn render(
        &mut self,
        _window: &mut Window,
        _cx: &mut Context<ReactiveView<Self>>,
    ) -> impl IntoElement {
        div()
            .size_full()
            .bg(rgb(0x1e1e1e))
            .text_color(rgb(0xe0e0e0))
            .child(ReactiveChild::new(self.child.clone()))
    }
}

fn cycle_at_the_embedding_site(cx: &mut AsyncApp) -> ScenarioFuture<'_> {
    Box::pin(async move {
        let baseline = rsconnect::count();
        let mut gate = cyc_gate::Reactive::new(CycGate { embed: false });
        let panic_seen: Rc<RefCell<Option<String>>> = Rc::new(RefCell::new(None));
        let parent_slot: Rc<RefCell<Option<Entity<ReactiveView<CycParent>>>>> =
            Rc::new(RefCell::new(None));

        let opening = cx.open_window(WindowOptions::default(), {
            let panic_seen = Rc::clone(&panic_seen);
            let parent_slot = Rc::clone(&parent_slot);
            let gate = gate.clone();
            move |_window, ctx| {
                let child = ctx.new(|_| {
                    ReactiveView::new(CycChild {
                        gate: gate.clone(),
                        parent_slot: Rc::clone(&parent_slot),
                        panic_seen: Rc::clone(&panic_seen),
                    })
                });
                let parent = ctx.new(|_| {
                    ReactiveView::new(CycParent {
                        child: child.clone(),
                    })
                });
                *parent_slot.borrow_mut() = Some(parent.clone());
                parent
            }
        });
        let handle = opening
            .await
            .map_err(|err| format!("opening the window failed: {err}"))?;
        let any_handle = AnyWindowHandle::from(handle);

        yield_to_platform(cx, Duration::from_millis(600)).await;
        force_frame(cx, &any_handle)?;

        if panic_seen.borrow().is_some() {
            return Err("the cycle guard must not fire while the hierarchy is acyclic".to_string());
        }

        // Embed the parent inside its own child: the edge would close a loop.
        gate.change_embed(|embed| *embed = true);
        force_frame(cx, &any_handle)?;

        let message = panic_seen.borrow().clone().ok_or_else(|| {
            "embedding a component inside one that already renders it must panic".to_string()
        })?;
        if !message.contains("component cycle detected") {
            return Err(format!("unexpected panic message: {message}"));
        }

        yield_to_platform(cx, Duration::from_millis(600)).await;
        close_and_quit(cx, &handle)?;
        drop(gate);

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
fn embedding_inside_an_ancestor_panics() {
    common::run_gui_test(cycle_at_the_embedding_site);
}
