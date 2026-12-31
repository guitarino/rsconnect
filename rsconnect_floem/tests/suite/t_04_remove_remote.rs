//! Remote teardown: removing the remote tears every mirror down, and writes
//! to the removed state notify nobody — before, during, or after re-adding
//! the remote. State created *after* the re-add mirrors like normal. The
//! window shows both states side by side: the old counter freezes at its
//! last value when the remote goes down, and the fresh one appears once the
//! re-add step creates it.

use crate::common;

use std::{cell::RefCell, rc::Rc};

use floem_reactive::{Effect, RwSignal, SignalUpdate};
use rsconnect_floem::FLOEM_REMOTE;
use rsconnect_macros::reactive;

#[reactive(counter)]
struct Counter {
    count: i32,
}

pub(crate) fn remove_remote_scenario(_ctx: common::Ctx) -> common::Scenario {
    let counter = counter::Reactive::new(Counter { count: 0 });

    // The window's second label reads the fresh state from this slot once the
    // re-add step fills it; headless never reads it.
    let slot: RwSignal<Option<counter::Reactive>> = RwSignal::new(None);

    #[cfg(feature = "windowed-tests")]
    let ui = Box::new({
        use floem::prelude::*;
        let counter = counter.clone();
        move || {
            // The label closures take their own handles per build: a nested
            // `move` closure would otherwise consume the outer capture and
            // make the factory `FnOnce`.
            let counter = counter.clone();
            Stack::horizontal()
                .children((
                    // Old state: freezes at its last value when the remote goes down.
                    Label::new(move || format!("old: {}", *counter.get_count())),
                    // Fresh state: appears when the re-add step fills the slot.
                    Label::new(move || match slot.get() {
                        Some(fresh) => format!("fresh: {}", *fresh.get_count()),
                        None => String::from("fresh: (waiting)"),
                    }),
                ))
                .style(|s| s.size_full().items_center().justify_center().gap(20))
                .into_any()
        }
    });

    let old_seen = Rc::new(RefCell::new(Vec::new()));
    let later_seen = Rc::new(RefCell::new(Vec::new()));
    Effect::new({
        let counter = counter.clone();
        let log = old_seen.clone();
        move |_| log.borrow_mut().push(*counter.get_count())
    });

    let steps: Vec<Box<dyn FnMut()>> = vec![
        Box::new({
            let mut counter = counter.clone();
            move || {
                counter.change_count(|count| *count = 1);
            }
        }),
        // Bridge down: the mirror above is disposed and writes notify nobody.
        Box::new(|| rsconnect::remove_remote(FLOEM_REMOTE)),
        Box::new({
            let mut counter = counter.clone();
            move || {
                counter.change_count(|count| *count = 2);
            }
        }),
        // Bridge back up, then create fresh state: it mirrors like normal
        // and keeps following changes.
        Box::new({
            let log = later_seen.clone();
            move || {
                rsconnect::add_remote(FLOEM_REMOTE);
                let mut fresh = counter::Reactive::new(Counter { count: 10 });
                Effect::new({
                    let observer = fresh.clone();
                    let log = log.clone();
                    move |_| log.borrow_mut().push(*observer.get_count())
                });
                // Hand the fresh state to the window's second label.
                slot.set(Some(fresh.clone()));
                fresh.change_count(|count| *count = 11);
            }
        }),
        // The removed state stays silent even with the remote back.
        Box::new({
            let mut counter = counter.clone();
            move || {
                counter.change_count(|count| *count = 3);
            }
        }),
    ];

    let verify = Box::new(move || {
        assert_eq!(*old_seen.borrow(), vec![0, 1]);
        assert_eq!(*later_seen.borrow(), vec![10, 11]);
    });

    common::Scenario {
        title: "t_04 remove remote",
        #[cfg(feature = "windowed-tests")]
        ui: Some(ui),
        steps,
        verify,
    }
}
