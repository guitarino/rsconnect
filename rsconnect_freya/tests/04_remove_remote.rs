//! Mirror lifecycle, remote removal: removing the remote stops and tears down
//! mirroring, re-adding resumes it for newly created state, and thread teardown
//! with live mirrors or a full workflow is safe. One unified flow with real
//! asserts: the visible phase narration runs in the window, the thread-safety
//! mechanics run synchronously in `verify`, in both tiers.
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

use freya::prelude::{ChildrenExt, ContainerExt, Effect, IntoElement, State, label};
use rsconnect_macros::reactive;

#[reactive(counter)]
struct Counter {
    count: i32,
}

/// Render `lines` as a stack of labels inside a padded rect.
fn lines_to_ui(lines: Vec<String>) -> freya::prelude::Element {
    let mut rect = freya::prelude::rect();
    for line in lines {
        rect = rect.child(label().text(line));
    }
    rect.padding(24.0).into_element()
}

fn remove_remote_scenario(ctx: common::Ctx) -> common::Scenario {
    let mut mirrored = counter::Reactive::new(Counter { count: 0 });

    // Phase narration lives in a Freya-native State (not rsconnect state):
    // removal tears down every rsconnect mirror, so the narration needs a
    // channel that keeps working, and its writes also re-render the UI, which
    // is how the UI discovers the post-re-add counter below.
    let mut status = State::create_global(String::from("phase 1: mirrored updates"));
    let new_counter_slot: Rc<RefCell<Option<counter::Reactive>>> = Rc::new(RefCell::new(None));

    let ui = Box::new({
        let mirrored = mirrored.clone();
        let new_counter_slot = Rc::clone(&new_counter_slot);
        move || {
            let mut lines = vec![
                status.read().to_string(),
                format!("Mirrored counter: {}", *mirrored.get_count()),
            ];
            if let Some(new_counter) = new_counter_slot.borrow().as_ref() {
                lines.push(format!(
                    "New counter (created after re-add): {}",
                    *new_counter.get_count()
                ));
            }
            lines_to_ui(lines)
        }
    });

    let mirrored_observed = Rc::new(RefCell::new(Vec::new()));
    let unmirrored_observed = Rc::new(RefCell::new(Vec::new()));
    let new_observed = Rc::new(RefCell::new(Vec::new()));

    let verify = Box::new({
        let mirrored_observed = Rc::clone(&mirrored_observed);
        let unmirrored_observed = Rc::clone(&unmirrored_observed);
        let new_observed = Rc::clone(&new_observed);
        move || {
            assert_eq!(
                *mirrored_observed.borrow(),
                vec![0, 1],
                "mirrored observer must freeze after removal"
            );
            assert_eq!(
                *unmirrored_observed.borrow(),
                vec![7],
                "state created while the remote was removed must not be mirrored"
            );
            assert_eq!(
                *new_observed.borrow(),
                vec![0, 1, 2],
                "re-adding the remote did not resume mirroring for new state"
            );

            // Thread-exit teardown with live mirrors must not panic (registry
            // teardown ordering).
            std::thread::spawn(|| {
                rsconnect::add_remote(rsconnect_freya::FREYA_REMOTE);
                let s = counter::Reactive::new(Counter { count: 7 });
                assert_eq!(*s.get_count(), 7);
                // Never disposed: thread-exit cleanup must handle it.
            })
            .join()
            .expect("thread panicked");

            // A full remote workflow on a fresh thread (own harness) is safe.
            std::thread::spawn(|| {
                let harness = common::Harness::new();
                let (mut s, scope_handle) =
                    rsconnect::scope_with(|| counter::Reactive::new(Counter { count: 1 }));
                let runs = Rc::new(Cell::new(0));
                harness.spawn_effect({
                    let runs = Rc::clone(&runs);
                    let s = s.clone();
                    move || {
                        let _ = s.get_count();
                        runs.set(runs.get() + 1);
                    }
                });
                harness.poll();
                assert_eq!(runs.get(), 1);
                rsconnect::run_action(|| {
                    s.change_count(|c| *c = 2);
                    s.change_count(|c| *c = 3);
                });
                harness.poll();
                assert_eq!(runs.get(), 2);
                scope_handle.dispose();
            })
            .join()
            .expect("thread panicked");
        }
    });

    let body = Box::pin(async move {
        Effect::create_global({
            let counter = mirrored.clone();
            move || {
                mirrored_observed.borrow_mut().push(*counter.get_count());
            }
        });
        ctx.pace().await;

        // Phase 1: the mirror delivers.
        mirrored.change_count(|c| *c = 1);
        ctx.pace().await;

        // Phase 2: removal tears the mirror down; changes stop landing. State
        // created while removed is not mirrored at all: reads still work, but
        // nothing subscribes.
        *status.write() = String::from("phase 2: remote removed, changes no longer propagate");
        rsconnect::remove_remote(rsconnect_freya::FREYA_REMOTE);
        mirrored.change_count(|c| *c = 2);
        let mut unmirrored = counter::Reactive::new(Counter { count: 7 });
        Effect::create_global({
            let counter = unmirrored.clone();
            move || {
                unmirrored_observed.borrow_mut().push(*counter.get_count());
            }
        });
        ctx.pace().await;
        unmirrored.change_count(|c| *c = 8);
        ctx.pace().await;

        // Phase 3: re-adding resumes mirroring for newly created state.
        rsconnect::add_remote(rsconnect_freya::FREYA_REMOTE);
        let mut new_counter = counter::Reactive::new(Counter { count: 0 });
        Effect::create_global({
            let counter = new_counter.clone();
            move || {
                new_observed.borrow_mut().push(*counter.get_count());
            }
        });
        // Let the observer run its first pass before the counter changes, so
        // the initial value is observed too.
        ctx.pace().await;
        *new_counter_slot.borrow_mut() = Some(new_counter.clone());
        // Writing the narration re-renders the UI, which discovers the new
        // counter and subscribes to its mirror.
        *status.write() =
            String::from("phase 3: remote re-added, newly created state mirrors again");
        new_counter.change_count(|c| *c = 1);
        ctx.pace().await;
        new_counter.change_count(|c| *c = 2);
        ctx.pace().await;
    });

    common::Scenario {
        title: "rsconnect_freya · remove remote",
        ui: Some(ui),
        body,
        verify,
    }
}

fn main() {
    common::run_scenario(remove_remote_scenario);
}
