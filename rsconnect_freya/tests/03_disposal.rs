//! Mirror lifecycle, disposal: tearing a scope down stops its mirrors while
//! leaving sibling state mirroring, disposal inside an action is safe, and the
//! rsconnect graph returns to baseline after full disposal. All of it is one
//! unified flow with real asserts: the visible scenario phases run first, then
//! the mechanics phases, and `verify` asserts everything in both tiers.
//!
//! This file is a `harness = false` target: `main()` runs the scenario in the
//! windowed tier (`RSCONNECT_FREYA_WINDOWED=1` and `--features windowed-tests`,
//! on the main thread where winit builds event loops) or the headless tier
//! (plain `cargo test`). One scenario per file, so the windowed tier always
//! builds exactly one winit event loop per process.

#![allow(dead_code)]

mod common;

use std::{
    cell::{Cell, RefCell},
    rc::Rc,
};

use freya::prelude::{ChildrenExt, ContainerExt, Effect, IntoElement, label};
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

/// Render `lines` as a stack of labels inside a padded rect.
fn lines_to_ui(lines: Vec<String>) -> freya::prelude::Element {
    let mut rect = freya::prelude::rect();
    for line in lines {
        rect = rect.child(label().text(line));
    }
    rect.padding(24.0).into_element()
}

fn disposal_scenario(ctx: common::Ctx) -> common::Scenario {
    let mut outer = counter::Reactive::new(Counter { count: 0 });
    let (mut inner, inner_scope) =
        rsconnect::scope_with(|| counter::Reactive::new(Counter { count: 0 }));

    // The inner label renders the last value its observer recorded: once the
    // scope is disposed, reading the signal itself is off the table, but the
    // displayed value must simply stop updating.
    let last_inner = Rc::new(RefCell::new(0));

    let ui = Box::new({
        let outer = outer.clone();
        let last_inner = Rc::clone(&last_inner);
        move || {
            lines_to_ui(vec![
                format!("Outer: {} (live)", *outer.get_count()),
                format!("Inner: {} (scope disposed, frozen)", *last_inner.borrow()),
            ])
        }
    });

    let outer_observed = Rc::new(RefCell::new(Vec::new()));
    let inner_observed = Rc::new(RefCell::new(Vec::new()));

    // Mechanics-phase recorders.
    let action_runs = Rc::new(Cell::new(0));
    let outer2_runs = Rc::new(Cell::new(0));
    let inner2_runs = Rc::new(Cell::new(0));

    let verify = Box::new({
        let outer_observed = Rc::clone(&outer_observed);
        let inner_observed = Rc::clone(&inner_observed);
        let action_runs = Rc::clone(&action_runs);
        let outer2_runs = Rc::clone(&outer2_runs);
        let inner2_runs = Rc::clone(&inner2_runs);
        move || {
            assert_eq!(
                *inner_observed.borrow(),
                vec![0, 1],
                "inner observer must freeze after disposal"
            );
            assert_eq!(
                *outer_observed.borrow(),
                vec![0, 1, 2, 3],
                "the outer mirror was torn down with the inner scope"
            );
            assert_eq!(
                action_runs.get(),
                1,
                "disposal inside an action still notified"
            );
            assert_eq!(
                inner2_runs.get(),
                1,
                "inner effect re-ran after its scope was disposed"
            );
            assert_eq!(
                outer2_runs.get(),
                2,
                "outer mirror was torn down with the inner scope"
            );

            // Graph accounting: full disposal returns rsconnect to baseline.
            let baseline = rsconnect::count();
            let scope_handle = rsconnect::scope(|| {
                for i in 0..10 {
                    let s = counter::Reactive::new(Counter { count: i });
                    let _ = s.get_count();
                    let _ = s.get_doubled();
                }
            });
            assert!(
                rsconnect::count() > baseline,
                "mirrored nodes should add to the rsconnect graph"
            );
            scope_handle.dispose();
            assert_eq!(
                rsconnect::count(),
                baseline,
                "rsconnect graph leaked after disposal (mirrors included)"
            );
        }
    });

    let body = Box::pin(async move {
        // Phase 1: both mirrors deliver, then the inner scope is torn down.
        Effect::create_global({
            let counter = outer.clone();
            move || {
                outer_observed.borrow_mut().push(*counter.get_count());
            }
        });
        Effect::create_global({
            let counter = inner.clone();
            let last_inner = Rc::clone(&last_inner);
            move || {
                let value = *counter.get_count();
                inner_observed.borrow_mut().push(value);
                *last_inner.borrow_mut() = value;
            }
        });
        ctx.pace().await;

        outer.change_count(|c| *c = 1);
        inner.change_count(|c| *c = 1);
        ctx.pace().await;

        inner_scope.dispose();
        outer.change_count(|c| *c = 2);
        ctx.pace().await;
        outer.change_count(|c| *c = 3);
        ctx.pace().await;

        // Phase 2: disposal re-enters the remote hooks mid-action. The mirror
        // is torn down, pending writes are pruned, and the flush at the end of
        // the action is a no-op instead of a resurrected notification.
        let (s, scope_handle) =
            rsconnect::scope_with(|| counter::Reactive::new(Counter { count: 1 }));
        Effect::create_global({
            let s = s.clone();
            let action_runs = Rc::clone(&action_runs);
            move || {
                let _ = s.get_count();
                action_runs.set(action_runs.get() + 1);
            }
        });
        ctx.pace().await;
        rsconnect::run_action(|| {
            scope_handle.dispose();
        });
        ctx.pace().await;

        // Phase 3: nested scope disposal tears down only its own mirrors.
        let mut outer2 = counter::Reactive::new(Counter { count: 0 });
        let (inner2, inner2_scope) =
            rsconnect::scope_with(|| counter::Reactive::new(Counter { count: 1 }));
        Effect::create_global({
            let counter = outer2.clone();
            let outer2_runs = Rc::clone(&outer2_runs);
            move || {
                let _ = counter.get_count();
                outer2_runs.set(outer2_runs.get() + 1);
            }
        });
        Effect::create_global({
            let counter = inner2.clone();
            let inner2_runs = Rc::clone(&inner2_runs);
            move || {
                let _ = counter.get_count();
                inner2_runs.set(inner2_runs.get() + 1);
            }
        });
        ctx.pace().await;
        inner2_scope.dispose();
        outer2.change_count(|c| *c = 1);
        ctx.pace().await;
    });

    common::Scenario {
        title: "rsconnect_freya · scope disposal",
        ui: Some(ui),
        body,
        verify,
    }
}

fn main() {
    common::run_scenario(disposal_scenario);
}
