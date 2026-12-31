//! Read forwarding: tracked reads subscribe through the remote. Several
//! Floem effects on one state all get notified, a late subscriber sees the
//! current value on its first pass, and a batched action notifies everyone
//! once with the final value.

use crate::common;

use std::{cell::RefCell, rc::Rc};

use floem_reactive::Effect;
use rsconnect_macros::reactive;

#[reactive(counter)]
struct Counter {
    count: i32,
}

pub(crate) fn read_forwarding_scenario(_ctx: common::Ctx) -> common::Scenario {
    let counter = counter::Reactive::new(Counter { count: 0 });

    #[cfg(feature = "windowed-tests")]
    let ui = Box::new({
        use floem::{IntoView, views::Label};
        let counter = counter.clone();
        move || {
            // The label closure takes its own handle per build: a nested
            // `move` closure would otherwise consume the outer capture and
            // make the factory `FnOnce`.
            let counter = counter.clone();
            Label::new(move || format!("Count: {}", *counter.get_count())).into_any()
        }
    });

    // First observer: records every value from the moment it subscribes.
    let early_seen = Rc::new(RefCell::new(Vec::new()));
    Effect::new({
        let counter = counter.clone();
        let log = early_seen.clone();
        move |_| log.borrow_mut().push(*counter.get_count())
    });
    // Second observer: created later, from inside a step.
    let late_seen = Rc::new(RefCell::new(Vec::new()));

    let steps: Vec<Box<dyn FnMut()>> = vec![
        Box::new({
            let mut counter = counter.clone();
            move || {
                counter.change_count(|count| *count = 1);
            }
        }),
        Box::new({
            let mut counter = counter.clone();
            move || {
                counter.change_count(|count| *count = 2);
            }
        }),
        // A late subscriber's first pass reads the current value: 2.
        Box::new({
            let counter = counter.clone();
            let log = late_seen.clone();
            move || {
                // The inner effect takes its own handles: an `FnMut` body
                // cannot move its captures out.
                Effect::new({
                    let counter = counter.clone();
                    let log = log.clone();
                    move |_| log.borrow_mut().push(*counter.get_count())
                });
            }
        }),
        Box::new({
            let mut counter = counter.clone();
            move || {
                rsconnect::run_action(|| {
                    counter.change_count(|count| *count = 3);
                    counter.change_count(|count| *count = 4);
                })
            }
        }),
    ];

    let verify = Box::new(move || {
        // Both observers see the batched final value; the late one only from
        // its creation on.
        assert_eq!(*early_seen.borrow(), vec![0, 1, 2, 4]);
        assert_eq!(*late_seen.borrow(), vec![2, 4]);
    });

    common::Scenario {
        title: "t_01 read forwarding",
        #[cfg(feature = "windowed-tests")]
        ui: Some(ui),
        steps,
        verify,
    }
}
