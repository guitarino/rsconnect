//! Reactive setup: the provider and consumer hooks run inside view
//! construction in the windowed tier and inside the providing scope in the
//! headless tier, the way an app's views do. A nested provider shadows the
//! ancestor for its subtree, and disposing the providing scope tears every
//! mount's graph down — the thread's graph returns to its pre-scenario
//! baseline.

use crate::common;

use std::{cell::RefCell, rc::Rc};

use floem_reactive::{Effect, Scope};
use rsconnect::ReactiveSetup;
use rsconnect_floem::{use_reactive_provider, use_reactive_state};
use rsconnect_macros::reactive;

#[cfg(feature = "windowed-tests")]
use floem::prelude::*;

#[reactive(counter)]
struct Counter {
    count: i32,
}

/// The two hooks an app calls in its views, in the order views call them:
/// `use_reactive_provider` in the root view position owns the state for the
/// subtree, and `use_reactive_state` in a descendant position reads the same
/// provided state. The observer effect records every value the consumer's
/// state delivers, so the headless tier can assert on it; `mounted` hands
/// the provider's handle to the steps for direct writes.
///
/// Both tiers call this. The windowed tier wraps it in real views to show
/// them; the headless tier has no `floem` dependency to build views with, so
/// it runs the hooks inside the providing scope, which is the context view
/// construction provides anyway.
fn provide_and_consume(
    setup: &ReactiveSetup<counter::Reactive>,
    observed: Rc<RefCell<Vec<i32>>>,
    mounted: &Rc<RefCell<Option<counter::Reactive>>>,
) -> counter::Reactive {
    // Provider hook, in the root view position.
    let counter = use_reactive_provider(setup);
    *mounted.borrow_mut() = Some(counter.clone());

    // Consumer hook, in the descendant view position.
    let consumer = use_reactive_state(|counter: &counter::Reactive| counter.clone());
    Effect::new({
        let log = observed.clone();
        move |_| {
            log.borrow_mut().push(*consumer.get_count());
        }
    });

    counter
}

/// The windowed tier's view: the hooks above run inside real view
/// construction, and the subtree shows the provided state with a button that
/// writes it.
#[cfg(feature = "windowed-tests")]
fn app_view(
    setup: &ReactiveSetup<counter::Reactive>,
    observed: Rc<RefCell<Vec<i32>>>,
    mounted: &Rc<RefCell<Option<counter::Reactive>>>,
) -> impl IntoView {
    let counter = provide_and_consume(setup, observed, mounted);

    let display = counter.clone();
    Stack::vertical()
        .children((
            Label::new(move || format!("Provided count: {}", *display.get_count())),
            Button::new().children("Increment").on_click({
                let mut counter = counter.clone();
                move |_| {
                    counter.change_count(|count| *count += 1);
                }
            }),
        ))
        .style(|s| s.size_full().items_center().justify_center().gap(10))
}

pub(crate) fn reactive_setup_scenario(ctx: common::Ctx) -> common::Scenario {
    // Nothing exists on this thread yet: this is the baseline to return to.
    let baseline = rsconnect::count();

    let setup = ReactiveSetup::new(|| counter::Reactive::new(Counter { count: 0 }));
    let scope = Scope::new();
    let observed = Rc::new(RefCell::new(Vec::new()));
    let mounted: Rc<RefCell<Option<counter::Reactive>>> = Rc::new(RefCell::new(None));

    #[cfg(feature = "windowed-tests")]
    let ui = Box::new({
        let setup = setup.clone();
        let observed = observed.clone();
        let mounted = Rc::clone(&mounted);
        move || app_view(&setup, observed.clone(), &mounted).into_any()
    });

    let mut steps: Vec<Box<dyn FnMut()>> = Vec::new();
    if !ctx.windowed() {
        // The windowed tier builds the view at launch; headless builds the
        // hooks' context here, in the providing scope.
        steps.push(Box::new({
            let setup = setup.clone();
            let observed = observed.clone();
            let mounted = Rc::clone(&mounted);
            move || {
                scope.enter(|| {
                    provide_and_consume(&setup, observed.clone(), &mounted);
                });
            }
        }));
    }
    steps.push(Box::new({
        let mounted = Rc::clone(&mounted);
        move || {
            let mut counter = mounted.borrow().clone().expect("the view to be built");
            counter.change_count(|count| *count = 1);
        }
    }));
    // A child scope provides its own state of the same type: consumers in
    // that subtree see the shadow, the ancestor keeps its own.
    steps.push(Box::new({
        let shadow_setup = ReactiveSetup::new(|| counter::Reactive::new(Counter { count: 50 }));
        let outer = mounted.clone();
        move || {
            scope.enter(|| {
                let child = scope.create_child();
                child.enter(|| {
                    let _shadow = use_reactive_provider(&shadow_setup);
                    let seen = use_reactive_state(|c: &counter::Reactive| *c.get_count());
                    assert_eq!(seen, 50, "the nested provider should shadow the ancestor");
                });
                let outer = outer.borrow().clone().expect("the view to be built");
                assert_eq!(*outer.get_count(), 1, "the ancestor keeps its own state");
            });
        }
    }));
    // Teardown: disposing the providing scope drops every mount, shadow
    // included, and the graph must return to its baseline.
    steps.push(Box::new(move || scope.dispose()));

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
