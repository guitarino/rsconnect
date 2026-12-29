//! Basic propagation: rsconnect state changes re-run a Freya effect that read
//! the state, and eager writes between notifications coalesce into one re-run.
//! This file is a `harness = false` target: `main()` runs the scenario in the
//! windowed tier (`RSCONNECT_FREYA_WINDOWED=1` + `--features windowed-tests`,
//! on the main thread where winit builds event loops) or the headless tier
//! (plain `cargo test`).

#![allow(dead_code)]

mod common;

use std::{cell::RefCell, rc::Rc};

use freya::prelude::{ChildrenExt, Effect, IntoElement, label, rect};
use rsconnect_macros::reactive;

#[reactive(counter)]
struct Counter {
    count: i32,
}

fn counter_scenario(ctx: common::Ctx) -> common::Scenario {
    let mut counter = counter::Reactive::new(Counter { count: 0 });

    // UI: the mirrored value rendered through Freya itself. The tracked read
    // subscribes the render context, so every mirror write re-renders.
    let ui = Box::new({
        let counter = counter.clone();
        move || {
            let count = *counter.get_count();
            rect()
                .child(label().text(format!("Count: {count}")))
                .into_element()
        }
    });

    // Observer effect: records every value the mirrored state delivers.
    let observed = Rc::new(RefCell::new(Vec::new()));

    let verify = Box::new({
        let observed = Rc::clone(&observed);
        move || {
            assert_eq!(
                *observed.borrow(),
                vec![0, 1, 3],
                "two eager writes should coalesce into one delivery of the final value"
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
        // Let the observer subscribe before the first change.
        ctx.pace().await;

        counter.change_count(|c| *c = 1);
        ctx.pace().await;

        // Two eager writes with no pause in between: Freya notifications
        // coalesce, so the observer re-runs once and sees the final value.
        counter.change_count(|c| *c = 2);
        counter.change_count(|c| *c = 3);
        ctx.pace().await;
    });

    common::Scenario {
        title: "rsconnect_freya · counter",
        ui: Some(ui),
        body,
        verify,
    }
}

fn main() {
    common::run_scenario(counter_scenario);
}
