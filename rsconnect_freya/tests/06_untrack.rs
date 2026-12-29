//! `untrack` chaining: untracked reads subscribe nothing on either side, and
//! `untrack`/`run_action` compose in both nesting orders. One unified flow with
//! real asserts: the visible tracked/untracked labels plus the rsconnect-side
//! batching mechanics run with pacing in both tiers.
//!
//! This file is a `harness = false` target: `main()` runs the scenario in the
//! windowed tier (`RSCONNECT_FREYA_WINDOWED=1` and `--features windowed-tests`,
//! on the main thread where winit builds event loops) or the headless tier
//! (plain `cargo test`).

#![allow(dead_code)]

mod common;

use std::{
    cell::{Cell, RefCell},
    rc::Rc,
};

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

fn untrack_scenario(ctx: common::Ctx) -> common::Scenario {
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

    let observed = Rc::new(RefCell::new(Vec::new()));
    let untracked_observed = Rc::new(RefCell::new(Vec::new()));

    // Mechanics-phase recorder: the action inside `untrack` must still batch
    // the rsconnect side (runs once at creation, once at the action flush).
    let batch_runs = Rc::new(Cell::new(0));

    let verify = Box::new({
        let observed = Rc::clone(&observed);
        let untracked_observed = Rc::clone(&untracked_observed);
        let batch_runs = Rc::clone(&batch_runs);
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
            assert_eq!(
                batch_runs.get(),
                2,
                "action inside untrack lost its batching"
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
                untracked_observed
                    .borrow_mut()
                    .push(*untrack(|| counter.get_count()));
            }
        });
        ctx.pace().await;

        // An action whose body also performs an untracked read: the batching
        // must survive, and the untracked read must subscribe nothing on
        // either side.
        rsconnect::run_action(|| {
            counter.change_count(|c| *c = 1);
            let _ = untrack(|| *counter.get_count());
        });
        ctx.pace().await;

        // The other nesting order: an action inside untrack.
        untrack(|| {
            rsconnect::run_action(|| {
                counter.change_count(|c| *c = 2);
            });
        });
        ctx.pace().await;

        // The rsconnect-side batching mechanics: two writes inside one action
        // (wrapped in `untrack`) must flush the rsconnect effect exactly once.
        let mut batch_counter = counter::Reactive::new(Counter { count: 0 });
        let _e = rsconnect::effect({
            let batch_runs = Rc::clone(&batch_runs);
            let counter = batch_counter.clone();
            move || {
                let _ = *counter.get_count();
                batch_runs.set(batch_runs.get() + 1);
            }
        });
        untrack(|| {
            rsconnect::run_action(|| {
                batch_counter.change_count(|c| *c = 5);
                batch_counter.change_count(|c| *c = 6);
            });
        });
        ctx.pace().await;
    });

    common::Scenario {
        title: "rsconnect_freya · untrack",
        ui: Some(ui),
        body,
        verify,
    }
}

fn main() {
    common::run_scenario(untrack_scenario);
}
