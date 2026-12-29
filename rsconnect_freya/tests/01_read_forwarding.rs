//! Read forwarding: tracked reads through the generated getters subscribe the
//! surrounding Freya context; reads wrapped in `untrack` opt out of the
//! coupling. The Signal-level untracked variants (peek/get_untracked/
//! with_untracked) never reach the remote at all, which rsconnect's own suite
//! pins. Through `Reactive`, the untracked path is `untrack`.
//!
//! This file is a `harness = false` target: `main()` runs the scenario in the
//! windowed tier (`RSCONNECT_FREYA_WINDOWED=1` + `--features windowed-tests`,
//! on the main thread where winit builds event loops) or the headless tier
//! (plain `cargo test`).

#![allow(dead_code)]

mod common;

use std::{cell::RefCell, rc::Rc};

use freya::prelude::{
    ChildrenExt, Component, Effect, IntoElement, label, rect, use_consume, use_provide_context,
};
use rsconnect::untrack;
use rsconnect_macros::reactive;

#[reactive(counter)]
struct Counter {
    count: i32,
}

/// Tracked read subscribes the mirror: this scope goes dirty on every change.
#[derive(PartialEq)]
struct TrackedLabel;
impl Component for TrackedLabel {
    fn render(&self) -> impl IntoElement {
        let counter = use_consume::<counter::Reactive>();
        label().text(format!("Tracked: {} (updates)", *counter.get_count()))
    }
}

/// The untracked read subscribes nothing: this scope never goes dirty and
/// renders exactly once, so the value stays frozen.
#[derive(PartialEq)]
struct UntrackedLabel;
impl Component for UntrackedLabel {
    fn render(&self) -> impl IntoElement {
        let counter = use_consume::<counter::Reactive>();
        label().text(format!(
            "Untracked: {} (stays 0)",
            *untrack(|| counter.get_count())
        ))
    }
}

fn read_forwarding_scenario(ctx: common::Ctx) -> common::Scenario {
    let mut counter = counter::Reactive::new(Counter { count: 0 });

    // Two separate component scopes; one closure would re-run whole on every
    // change and the "frozen" label would track along with it.
    let ui = Box::new({
        let counter = counter.clone();
        move || {
            use_provide_context(|| counter.clone());
            rect()
                .child(TrackedLabel)
                .child(UntrackedLabel)
                .into_element()
        }
    });

    // Observers: a tracked reader that must re-run on every change, and an
    // untracked reader that must run exactly once.
    let observed = Rc::new(RefCell::new(Vec::new()));
    let untracked_observed = Rc::new(RefCell::new(Vec::new()));

    let verify = Box::new({
        let observed = Rc::clone(&observed);
        let untracked_observed = Rc::clone(&untracked_observed);
        move || {
            assert_eq!(
                *observed.borrow(),
                vec![0, 1, 2],
                "tracked observer should re-run on every change"
            );
            assert_eq!(
                *untracked_observed.borrow(),
                vec![0],
                "untracked read subscribed the Freya effect: it must run exactly once"
            );
        }
    });

    let body = Box::pin(async move {
        Effect::create_global({
            let counter = counter.clone();
            move || {
                observed.borrow_mut().push(*counter.get_count());
            }
        });
        Effect::create_global({
            let counter = counter.clone();
            move || {
                // The rsconnect read is untracked, and the remote chain must
                // suspend Freya tracking as well.
                untracked_observed
                    .borrow_mut()
                    .push(*untrack(|| counter.get_count()));
            }
        });
        ctx.pace().await;

        counter.change_count(|c| *c = 1);
        ctx.pace().await;
        counter.change_count(|c| *c = 2);
        ctx.pace().await;
    });

    common::Scenario {
        title: "rsconnect_freya · read forwarding",
        ui: Some(ui),
        body,
        verify,
    }
}

fn main() {
    common::run_scenario(read_forwarding_scenario);
}
