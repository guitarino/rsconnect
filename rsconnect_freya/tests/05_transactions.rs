//! Transactions: `run_action`/`batch` flush both sides once with a consistent
//! state, and rsconnect-internal reads during a flush never leak subscriptions
//! to the surrounding Freya context. Everything is one unified flow: the
//! visible batching scenario plus every mechanics phase run with pacing in both
//! tiers, and `verify` holds the real asserts.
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

use freya::prelude::{ChildrenExt, Effect, IntoElement, label, rect};
use rsconnect_macros::reactive;

#[reactive(pair)]
struct Pair {
    a: i32,
    b: i32,
}

fn transactions_scenario(ctx: common::Ctx) -> common::Scenario {
    let mut pair = pair::Reactive::new(Pair { a: 1, b: 2 });

    // UI: both fields rendered; the batched step must land as one update.
    let ui = Box::new({
        let pair = pair.clone();
        move || {
            let (a, b) = (*pair.get_a(), *pair.get_b());
            rect()
                .child(label().text(format!("A: {a}   B: {b}")))
                .into_element()
        }
    });

    // One observer watching both fields: without remote batching it would be
    // notified once per rsconnect write.
    let observed = Rc::new(RefCell::new(Vec::new()));

    // Mechanics-phase recorders.
    let batch_observed = Rc::new(RefCell::new(Vec::new()));
    let nested_observed = Rc::new(RefCell::new(Vec::new()));
    let consistency_runs = Rc::new(Cell::new(0));
    let leak1_rs = Rc::new(Cell::new(0));
    let leak1_freya = Rc::new(Cell::new(0));
    let leak2_rs = Rc::new(Cell::new(0));
    let leak2_freya = Rc::new(Cell::new(0));
    let legit_runs = Rc::new(Cell::new(0));
    let legit_last = Rc::new(Cell::new(0));

    let verify = Box::new({
        let observed = Rc::clone(&observed);
        let batch_observed = Rc::clone(&batch_observed);
        let nested_observed = Rc::clone(&nested_observed);
        let consistency_runs = Rc::clone(&consistency_runs);
        let leak1_rs = Rc::clone(&leak1_rs);
        let leak1_freya = Rc::clone(&leak1_freya);
        let leak2_rs = Rc::clone(&leak2_rs);
        let leak2_freya = Rc::clone(&leak2_freya);
        let legit_runs = Rc::clone(&legit_runs);
        let legit_last = Rc::clone(&legit_last);
        move || {
            assert_eq!(
                *observed.borrow(),
                vec![(1, 2), (10, 20), (11, 20)],
                "Freya effects did not flush exactly once per action"
            );
            assert_eq!(
                *batch_observed.borrow(),
                vec![(1, 2), (10, 20)],
                "`batch` did not flush the Freya side exactly once"
            );
            assert_eq!(
                *nested_observed.borrow(),
                vec![1, 4],
                "nested actions flushed more than once"
            );
            assert_eq!(
                consistency_runs.get(),
                2,
                "the remote chain disturbed rsconnect's own batching"
            );
            // 1 at creation + 1 for the action flush + 1 for the trailing
            // `change_b` (the rsconnect effect tracks both fields). The leak
            // check is that the FREYA counter stayed at 1.
            assert_eq!(
                leak1_rs.get(),
                3,
                "rsconnect side did not flush exactly once per change around the Freya effect"
            );
            assert_eq!(
                leak1_freya.get(),
                1,
                "the Freya effect re-ran: internal rsconnect reads leaked a subscription"
            );
            // Same accounting as leak gate 1: creation + inline flush +
            // trailing `change_b`.
            assert_eq!(
                leak2_rs.get(),
                3,
                "rsconnect side did not flush exactly once per change around the Freya effect"
            );
            assert_eq!(
                leak2_freya.get(),
                1,
                "the Freya effect re-ran on the inline flush: internal reads leaked a subscription"
            );
            assert_eq!(
                (legit_runs.get(), legit_last.get()),
                (2, 9),
                "a legitimate read inside an action did not subscribe the Freya effect"
            );

            // `run_action` returns the closure's result through the chain.
            let mut ret_pair = pair::Reactive::new(Pair { a: 1, b: 0 });
            let out = rsconnect::run_action(|| {
                ret_pair.change_a(|v| *v = 41);
                *ret_pair.get_a() + 1
            });
            assert_eq!(out, 42);
        }
    });

    let body = Box::pin(async move {
        // Visible scenario: one observer watching both fields.
        Effect::create_global({
            let pair = pair.clone();
            move || {
                observed.borrow_mut().push((*pair.get_a(), *pair.get_b()));
            }
        });
        ctx.pace().await;

        rsconnect::run_action(|| {
            pair.change_a(|v| *v = 10);
            pair.change_b(|v| *v = 20);
        });
        ctx.pace().await;

        // Writes outside an action still notify eagerly.
        pair.change_a(|v| *v = 11);
        ctx.pace().await;

        // `batch` is an alias for `run_action` and batches identically.
        let mut batch_pair = pair::Reactive::new(Pair { a: 1, b: 2 });
        Effect::create_global({
            let pair = batch_pair.clone();
            move || {
                batch_observed
                    .borrow_mut()
                    .push((*pair.get_a(), *pair.get_b()));
            }
        });
        ctx.pace().await;
        rsconnect::batch(|| {
            batch_pair.change_a(|v| *v = 10);
            batch_pair.change_b(|v| *v = 20);
        });
        ctx.pace().await;

        // Nested actions flush once, with the final state.
        let mut nested_pair = pair::Reactive::new(Pair { a: 1, b: 0 });
        Effect::create_global({
            let pair = nested_pair.clone();
            move || {
                nested_observed.borrow_mut().push(*pair.get_a());
            }
        });
        ctx.pace().await;
        rsconnect::run_action(|| {
            nested_pair.change_a(|v| *v = 2);
            rsconnect::run_action(|| {
                nested_pair.change_a(|v| *v = 3);
            });
            nested_pair.change_a(|v| *v = 4);
        });
        ctx.pace().await;

        // The remote chain must not disturb rsconnect's own batching: the
        // rsconnect effect runs once at creation and once per action flush.
        let mut consistency_pair = pair::Reactive::new(Pair { a: 1, b: 2 });
        let _e = rsconnect::effect({
            let consistency_runs = Rc::clone(&consistency_runs);
            let pair = consistency_pair.clone();
            move || {
                let _ = *pair.get_a() + *pair.get_b();
                consistency_runs.set(consistency_runs.get() + 1);
            }
        });
        ctx.pace().await;
        rsconnect::run_action(|| {
            consistency_pair.change_a(|v| *v = 10);
            consistency_pair.change_b(|v| *v = 20);
        });
        ctx.pace().await;

        // Leak gate 1: an action run inside a Freya effect. The rsconnect
        // effect re-runs during the flush and reads `a`/`b`: those internal
        // reads must NOT subscribe the surrounding Freya effect (it reads no
        // rsconnect values itself), or the effect would re-run its action
        // forever. Changing `b` afterwards must not re-run it either.
        let mut leak1_pair = pair::Reactive::new(Pair { a: 1, b: 2 });
        let _e1 = rsconnect::effect({
            let leak1_rs = Rc::clone(&leak1_rs);
            let pair = leak1_pair.clone();
            move || {
                let _ = *pair.get_a() + *pair.get_b();
                leak1_rs.set(leak1_rs.get() + 1);
            }
        });
        Effect::create_global({
            let mut leak1_pair = leak1_pair.clone();
            let leak1_freya = Rc::clone(&leak1_freya);
            move || {
                rsconnect::run_action(|| {
                    leak1_pair.change_a(|v| *v = 10);
                    leak1_pair.change_b(|v| *v = 20);
                });
                leak1_freya.set(leak1_freya.get() + 1);
            }
        });
        ctx.pace().await;
        leak1_pair.change_b(|v| *v = 3);
        ctx.pace().await;

        // Leak gate 2: the same leak through a plain write. A write from a
        // Freya effect flushes rsconnect effects inline.
        let mut leak2_pair = pair::Reactive::new(Pair { a: 1, b: 2 });
        let _e2 = rsconnect::effect({
            let leak2_rs = Rc::clone(&leak2_rs);
            let pair = leak2_pair.clone();
            move || {
                let _ = *pair.get_a() + *pair.get_b();
                leak2_rs.set(leak2_rs.get() + 1);
            }
        });
        Effect::create_global({
            let mut leak2_pair = leak2_pair.clone();
            let leak2_freya = Rc::clone(&leak2_freya);
            move || {
                // Flushes `_e2` inline; its reads must not subscribe this effect.
                leak2_pair.change_a(|v| *v = 5);
                leak2_freya.set(leak2_freya.get() + 1);
            }
        });
        ctx.pace().await;
        leak2_pair.change_b(|v| *v = 3);
        ctx.pace().await;

        // A legitimate read inside an action still subscribes: the gate blocks
        // reads performed BY rsconnect effects, not reads the Freya effect
        // performs itself inside an action closure.
        let mut legit_pair = pair::Reactive::new(Pair { a: 1, b: 0 });
        Effect::create_global({
            let pair = legit_pair.clone();
            let legit_runs = Rc::clone(&legit_runs);
            let legit_last = Rc::clone(&legit_last);
            move || {
                rsconnect::run_action(|| {
                    legit_last.set(*pair.get_a()); // legitimate read inside the action
                });
                legit_runs.set(legit_runs.get() + 1);
            }
        });
        ctx.pace().await;
        legit_pair.change_a(|v| *v = 9);
        ctx.pace().await;
    });

    common::Scenario {
        title: "rsconnect_freya · transactions",
        ui: Some(ui),
        body,
        verify,
    }
}

fn main() {
    common::run_scenario(transactions_scenario);
}
