//! Basic propagation: an rsconnect write re-runs a Floem effect that read the
//! state, and writes inside one [`rsconnect::run_action`] coalesce into a
//! single re-run with the final value.

use crate::common;

use std::{cell::RefCell, rc::Rc};

use floem_reactive::Effect;
use rsconnect_macros::reactive;

#[reactive(counter)]
struct Counter {
    count: i32,
}

pub(crate) fn counter_scenario(_ctx: common::Ctx) -> common::Scenario {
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

    // Observer effect: records every value the state delivers. The effect's
    // first pass runs now and records the initial value.
    let observed = Rc::new(RefCell::new(Vec::new()));
    Effect::new({
        let counter = counter.clone();
        let log = observed.clone();
        move |_| log.borrow_mut().push(*counter.get_count())
    });

    let steps: Vec<Box<dyn FnMut()>> = vec![
        Box::new({
            let mut counter = counter.clone();
            move || {
                counter.change_count(|count| *count = 1);
            }
        }),
        // Two writes in one action: subscribers run once, with the final value.
        Box::new({
            let mut counter = counter.clone();
            move || {
                rsconnect::run_action(|| {
                    counter.change_count(|count| *count = 2);
                    counter.change_count(|count| *count = 3);
                })
            }
        }),
    ];

    let verify = Box::new(move || {
        assert_eq!(*observed.borrow(), vec![0, 1, 3]);
    });

    common::Scenario {
        title: "t_00 counter",
        #[cfg(feature = "windowed-tests")]
        ui: Some(ui),
        steps,
        verify,
    }
}
