//! Transactions: [`rsconnect::run_action`] delivers one update with the final
//! state, nested actions defer until the outermost ends, and a panicking
//! action still delivers the changes it committed before the panic.

use crate::common;

use std::{
    cell::RefCell,
    panic::{AssertUnwindSafe, catch_unwind},
    rc::Rc,
};

use floem_reactive::Effect;
use rsconnect_macros::reactive;

#[reactive(counter)]
struct Counter {
    count: i32,
}

pub(crate) fn transactions_scenario(_ctx: common::Ctx) -> common::Scenario {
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

    let observed = Rc::new(RefCell::new(Vec::new()));
    {
        let counter = counter.clone();
        let log = observed.clone();
        Effect::new(move |_| log.borrow_mut().push(*counter.get_count()));
    }

    let steps: Vec<Box<dyn FnMut()>> = vec![
        // One action, two writes: a single re-run with the final value.
        Box::new({
            let mut counter = counter.clone();
            move || {
                rsconnect::run_action(|| {
                    counter.change_count(|count| *count = 1);
                    counter.change_count(|count| *count = 2);
                })
            }
        }),
        // A nested action adds nothing until the outermost one ends.
        Box::new({
            let mut counter = counter.clone();
            move || {
                rsconnect::run_action(|| {
                    rsconnect::run_action(|| counter.change_count(|count| *count = 3));
                    counter.change_count(|count| *count = 4);
                })
            }
        }),
        // A panicking action still flushes what it committed: the effect must
        // see 5 even though the action unwound.
        Box::new({
            let mut counter = counter.clone();
            move || {
                let result = catch_unwind(AssertUnwindSafe(|| {
                    rsconnect::run_action(|| {
                        counter.change_count(|count| *count = 5);
                        panic!("boom");
                    })
                }));
                assert!(
                    result.is_err(),
                    "the panic should propagate out of run_action"
                );
            }
        }),
    ];

    let verify = Box::new(move || {
        assert_eq!(*observed.borrow(), vec![0, 2, 4, 5]);
    });

    common::Scenario {
        title: "t_05 transactions",
        #[cfg(feature = "windowed-tests")]
        ui: Some(ui),
        steps,
        verify,
    }
}
