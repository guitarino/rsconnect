//! Computed state: a derived value mirrors like any other signal, and
//! repeated changes do not grow the graph — the node and link counts stay
//! flat once the subscription exists.

use crate::common;

use std::{cell::RefCell, rc::Rc};

use floem_reactive::Effect;
use rsconnect_macros::{reactive, reactive_derived};

#[reactive(boxed, boxed_derived)]
struct Boxed {
    width: i32,
}

#[reactive_derived(boxed_derived, boxed)]
trait BoxedDerived {
    fn area(&self) -> i32 {
        *self.get_width() * 2
    }
}

pub(crate) fn computed_scenario(_ctx: common::Ctx) -> common::Scenario {
    let boxed = boxed::Reactive::new(Boxed { width: 0 });

    #[cfg(feature = "windowed-tests")]
    let ui = Box::new({
        use floem::{IntoView, views::Label};
        let boxed = boxed.clone();
        move || {
            // The label closure takes its own handle per build: a nested
            // `move` closure would otherwise consume the outer capture and
            // make the factory `FnOnce`.
            let boxed = boxed.clone();
            Label::new(move || format!("Area: {}", *boxed.get_area())).into_any()
        }
    });

    let observed = Rc::new(RefCell::new(Vec::new()));
    Effect::new({
        let boxed = boxed.clone();
        let log = observed.clone();
        move |_| log.borrow_mut().push(*boxed.get_area())
    });
    let graph = Rc::new(RefCell::new(Vec::new()));

    let steps: Vec<Box<dyn FnMut()>> = vec![
        Box::new({
            let mut boxed = boxed.clone();
            let graph = Rc::clone(&graph);
            move || {
                boxed.change_width(|width| *width = 5);
                graph.borrow_mut().push(rsconnect::count());
            }
        }),
        Box::new({
            let mut boxed = boxed.clone();
            let graph = Rc::clone(&graph);
            move || {
                boxed.change_width(|width| *width = 6);
                graph.borrow_mut().push(rsconnect::count());
            }
        }),
    ];

    let verify = Box::new(move || {
        assert_eq!(*observed.borrow(), vec![0, 10, 12]);
        // The second change reused the same nodes and links: nothing leaked.
        assert_eq!(graph.borrow()[0], graph.borrow()[1]);
    });

    common::Scenario {
        title: "t_02 computed",
        #[cfg(feature = "windowed-tests")]
        ui: Some(ui),
        steps,
        verify,
    }
}
