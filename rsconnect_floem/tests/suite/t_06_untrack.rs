//! Untrack: a read inside [`rsconnect::untrack`] never subscribes. The
//! effect below reads `b` tracked and `a` untracked; changing `a` alone
//! re-runs nothing, and the next tracked change still sees the fresh `a`.

use crate::common;

use std::{cell::RefCell, rc::Rc};

use floem_reactive::Effect;
use rsconnect_macros::reactive;

#[reactive(pair)]
struct Pair {
    a: i32,
    b: i32,
}

pub(crate) fn untrack_scenario(_ctx: common::Ctx) -> common::Scenario {
    let pair = pair::Reactive::new(Pair { a: 0, b: 0 });

    #[cfg(feature = "windowed-tests")]
    let ui = Box::new({
        use floem::{IntoView, views::Label};
        let pair = pair.clone();
        move || {
            // The label closure takes its own handle per build: a nested
            // `move` closure would otherwise consume the outer capture and
            // make the factory `FnOnce`.
            let pair = pair.clone();
            Label::new(move || format!("a: {}, b: {}", *pair.get_a(), *pair.get_b())).into_any()
        }
    });

    let observed = Rc::new(RefCell::new(Vec::new()));
    Effect::new({
        let pair = pair.clone();
        let log = observed.clone();
        move |_| {
            let b = *pair.get_b();
            let a = rsconnect::untrack(|| *pair.get_a());
            log.borrow_mut().push((a, b));
        }
    });

    let steps: Vec<Box<dyn FnMut()>> = vec![
        // Untracked: no subscription, no re-run.
        Box::new({
            let mut pair = pair.clone();
            move || {
                pair.change_a(|a| *a = 10);
            }
        }),
        // Tracked: one re-run, reading the fresh untracked value too.
        Box::new({
            let mut pair = pair.clone();
            move || {
                pair.change_b(|b| *b = 20);
            }
        }),
    ];

    let verify = Box::new(move || {
        assert_eq!(*observed.borrow(), vec![(0, 0), (10, 20)]);
    });

    common::Scenario {
        title: "t_06 untrack",
        #[cfg(feature = "windowed-tests")]
        ui: Some(ui),
        steps,
        verify,
    }
}
