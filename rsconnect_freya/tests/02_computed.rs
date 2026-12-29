//! Computeds mirror like signals: changing the source re-runs a Freya effect
//! that read the computed. The leak gate (getter reads performed while rsconnect
//! effects run must never subscribe the surrounding Freya context) runs as part
//! of the same unified flow: an effect that creates reactive state inside itself
//! is exercised alongside the visible computed, and every assertion runs in both
//! tiers.
//!
//! This file is a `harness = false` target: `main()` runs the scenario in the
//! windowed tier (`RSCONNECT_FREYA_WINDOWED=1` and `--features windowed-tests`,
//! on the main thread where winit builds event loops) or the headless tier
//! (plain `cargo test`). The windowed tier additionally shows the UI.

#![allow(dead_code)]

mod common;

use std::{
    cell::{Cell, RefCell},
    rc::Rc,
};

use freya::prelude::{ChildrenExt, Effect, IntoElement, label, rect};
use rsconnect_macros::{reactive, reactive_derived};

#[reactive(counter, counter_derived)]
struct Counter {
    count: i32,
}

#[reactive_derived(counter_derived, counter)]
trait CounterDerived {
    fn doubled(&self) -> i32 {
        *self.get_count() * 2
    }
}

fn computed_scenario(ctx: common::Ctx) -> common::Scenario {
    let mut counter = counter::Reactive::new(Counter { count: 2 });

    // UI: the computed rendered alongside its source; both labels must update
    // when the source changes.
    let ui = Box::new({
        let counter = counter.clone();
        move || {
            let count = *counter.get_count();
            let doubled = *counter.get_doubled();
            rect()
                .child(label().text(format!("Count: {count}")))
                .child(label().text(format!("Doubled: {doubled}")))
                .into_element()
        }
    });

    let observed = Rc::new(RefCell::new(Vec::new()));

    // Leak-gate mechanics: creating reactive state inside a Freya effect defers
    // the derived getter, and the mirror effect that tracks the computed
    // evaluates it while an rsconnect effect is current. Those internal reads
    // must not subscribe the surrounding Freya effect.
    let holder: Rc<RefCell<Option<counter::Reactive>>> = Rc::new(RefCell::new(None));
    let leak_runs = Rc::new(Cell::new(0));

    let verify = Box::new({
        let observed = Rc::clone(&observed);
        let leak_runs = Rc::clone(&leak_runs);
        move || {
            assert_eq!(
                *observed.borrow(),
                vec![4, 10],
                "computed deliveries: initial 2*2, then 5*2 after the source change"
            );
            assert_eq!(
                leak_runs.get(),
                1,
                "the getter's internal read leaked a subscription to the Freya effect"
            );
        }
    });

    let body = Box::pin(async move {
        Effect::create_global({
            let counter = counter.clone();
            move || {
                observed.borrow_mut().push(*counter.get_doubled());
            }
        });
        ctx.pace().await;

        counter.change_count(|c| *c = 5);
        ctx.pace().await;

        // Leak-gate phase: an effect that creates reactive state inside itself.
        Effect::create_global({
            let holder = Rc::clone(&holder);
            let leak_runs = Rc::clone(&leak_runs);
            move || {
                let state = counter::Reactive::new(Counter { count: 2 });
                *holder.borrow_mut() = Some(state);
                leak_runs.set(leak_runs.get() + 1);
            }
        });
        ctx.pace().await;

        // Changing the source re-runs the mirror (which re-evaluates the
        // getter), but the surrounding Freya effect must not re-run.
        holder
            .borrow_mut()
            .as_mut()
            .unwrap()
            .change_count(|c| *c = 5);
        ctx.pace().await;
    });

    common::Scenario {
        title: "rsconnect_freya · computed",
        ui: Some(ui),
        body,
        verify,
    }
}

fn main() {
    common::run_scenario(computed_scenario);
}
