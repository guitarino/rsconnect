//! Reactive setup: a provider mounted in a floem scope serves state to
//! consumers in its subtree, a nested provider shadows the ancestor for its
//! own subtree, and disposing the providing scope tears every mount's graph
//! down — the thread's graph returns to its pre-scenario baseline.

use crate::common;

use std::{cell::RefCell, rc::Rc};

use floem_reactive::{Effect, Scope};
use rsconnect::ReactiveSetup;
use rsconnect_floem::{use_reactive_provider, use_reactive_state};
use rsconnect_macros::reactive;

#[reactive(counter)]
struct Counter {
    count: i32,
}

pub(crate) fn reactive_setup_scenario(_ctx: common::Ctx) -> common::Scenario {
    // Nothing exists on this thread yet: this is the baseline to return to.
    let baseline = rsconnect::count();

    let setup = ReactiveSetup::new(|| counter::Reactive::new(Counter { count: 0 }));
    let scope = Scope::new();
    let observed = Rc::new(RefCell::new(Vec::new()));

    // Mount the provider and a consuming effect in the providing scope. The
    // effect reads through `use_reactive_state` on every run, so it
    // subscribes like any other tracked read.
    let counter = scope.enter(|| {
        let mounted = use_reactive_provider(&setup);
        let log = observed.clone();
        Effect::new(move |_| {
            let count = use_reactive_state(|counter: &counter::Reactive| *counter.get_count());
            log.borrow_mut().push(count);
        });
        mounted
    });

    #[cfg(feature = "windowed-tests")]
    let ui = Box::new({
        use floem::{IntoView, views::Label};
        let counter = counter.clone();
        move || {
            // The label closure takes its own handle per build: a nested
            // `move` closure would otherwise consume the outer capture and
            // make the factory `FnOnce`.
            let counter = counter.clone();
            Label::new(move || format!("Provided count: {}", *counter.get_count())).into_any()
        }
    });

    let steps: Vec<Box<dyn FnMut()>> = vec![
        Box::new({
            let mut counter = counter.clone();
            move || {
                counter.change_count(|count| *count = 1);
            }
        }),
        // A child scope provides its own state of the same type: consumers in
        // that subtree see the shadow, the ancestor keeps its own.
        Box::new({
            let shadow_setup = ReactiveSetup::new(|| counter::Reactive::new(Counter { count: 50 }));
            let outer = counter.clone();
            move || {
                scope.enter(|| {
                    let child = scope.create_child();
                    child.enter(|| {
                        let _shadow = use_reactive_provider(&shadow_setup);
                        let seen = use_reactive_state(|c: &counter::Reactive| *c.get_count());
                        assert_eq!(seen, 50, "the nested provider should shadow the ancestor");
                    });
                    assert_eq!(*outer.get_count(), 1, "the ancestor keeps its own state");
                });
            }
        }),
        // Teardown: disposing the providing scope drops every mount, shadow
        // included, and the graph must return to its baseline.
        Box::new(move || scope.dispose()),
    ];

    let verify = Box::new(move || {
        assert_eq!(*observed.borrow(), vec![0, 1]);
        assert_eq!(
            rsconnect::count(),
            baseline,
            "disposal should tear every mount down"
        );
    });

    common::Scenario {
        title: "t_07 reactive setup",
        #[cfg(feature = "windowed-tests")]
        ui: Some(ui),
        steps,
        verify,
    }
}
