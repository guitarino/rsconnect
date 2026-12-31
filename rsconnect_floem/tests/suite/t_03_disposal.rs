//! Disposal: disposing an rsconnect scope tears its state's graph down —
//! nodes and mirrors go with it — while state created elsewhere keeps
//! working.

use crate::common;

use std::{cell::RefCell, rc::Rc};

use floem_reactive::Effect;
use rsconnect_macros::reactive;

#[reactive(counter)]
struct Counter {
    count: i32,
}

pub(crate) fn disposal_scenario(_ctx: common::Ctx) -> common::Scenario {
    // State A lives in its own rsconnect scope, so the scenario can dispose
    // it and watch the graph shrink. State B is ordinary thread state.
    let (counter_a, scope_a) =
        rsconnect::scope_with(|| counter::Reactive::new(Counter { count: 0 }));
    let counter_b = counter::Reactive::new(Counter { count: 100 });

    #[cfg(feature = "windowed-tests")]
    let ui = Box::new({
        use floem::{IntoView, views::Label};
        let counter_b = counter_b.clone();
        move || {
            // The label closure takes its own handle per build: a nested
            // `move` closure would otherwise consume the outer capture and
            // make the factory `FnOnce`.
            let counter_b = counter_b.clone();
            Label::new(move || format!("B: {}", *counter_b.get_count())).into_any()
        }
    });

    let seen_a = Rc::new(RefCell::new(Vec::new()));
    let seen_b = Rc::new(RefCell::new(Vec::new()));
    {
        let counter_a = counter_a.clone();
        let log = seen_a.clone();
        Effect::new(move |_| log.borrow_mut().push(*counter_a.get_count()));
    }
    {
        let counter_b = counter_b.clone();
        let log = seen_b.clone();
        Effect::new(move |_| log.borrow_mut().push(*counter_b.get_count()));
    }
    // Graph size around the disposal, recorded by the step that performs it.
    let graph = Rc::new(RefCell::new(Vec::new()));

    let steps: Vec<Box<dyn FnMut()>> = vec![
        Box::new({
            let mut counter_a = counter_a.clone();
            move || {
                counter_a.change_count(|count| *count = 1);
            }
        }),
        // The scope owns itself into this step: it must outlive every earlier
        // step, and disposal happens exactly once.
        Box::new({
            let graph = Rc::clone(&graph);
            move || {
                graph.borrow_mut().push(rsconnect::count().0);
                scope_a.dispose();
                graph.borrow_mut().push(rsconnect::count().0);
            }
        }),
        Box::new({
            let mut counter_b = counter_b.clone();
            move || {
                counter_b.change_count(|count| *count = 201);
            }
        }),
    ];

    let verify = Box::new(move || {
        // A delivered its change before disposal and nothing after.
        assert_eq!(*seen_a.borrow(), vec![0, 1]);
        // B is untouched by A's teardown and keeps delivering.
        assert_eq!(*seen_b.borrow(), vec![100, 201]);
        // Disposal removed A's nodes (signal plus mirror) from the graph.
        let [before, after] = graph.borrow()[..] else {
            panic!("disposal step never ran");
        };
        assert!(
            after < before,
            "graph did not shrink on dispose: {before} -> {after}"
        );
    });

    common::Scenario {
        title: "t_03 disposal",
        #[cfg(feature = "windowed-tests")]
        ui: Some(ui),
        steps,
        verify,
    }
}
