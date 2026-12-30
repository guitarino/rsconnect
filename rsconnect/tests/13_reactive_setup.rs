//! ReactiveSetup with macro-generated reactive structs: mounted state carries
//! its derivations, the factory runs once per mount, effects the factory
//! created stop with the mount scope, disposing one mount leaves its siblings
//! alone, and cloning a setup shares its factory.

use rsconnect::{ReactiveSetup, count, effect};
use rsconnect_macros::{reactive, reactive_derived};
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
};

#[reactive(person, person_derived)]
struct Person {
    name: String,
}

#[reactive_derived(person_derived, person)]
trait PersonDerived {
    fn greeting(&self) -> String {
        format!("Hello, {}!", *self.get_name())
    }
}

#[reactive(trigger)]
struct Trigger {
    value: i32,
}

fn person_setup() -> ReactiveSetup<person::Reactive> {
    ReactiveSetup::new(|| {
        person::Reactive::new(Person {
            name: "Ada".to_string(),
        })
    })
}

#[test]
fn mounted_state_carries_its_derivations() {
    let setup = person_setup();
    let mut person = setup.mount().0;

    assert_eq!(*person.get_greeting(), "Hello, Ada!");

    person.change_name(|name| *name = "Grace".to_string());
    assert_eq!(*person.get_greeting(), "Hello, Grace!");
}

#[test]
fn the_factory_runs_once_per_mount() {
    let runs = Rc::new(Cell::new(0));
    let setup = ReactiveSetup::new({
        let runs = Rc::clone(&runs);
        move || {
            runs.set(runs.get() + 1);
            person::Reactive::new(Person {
                name: "Ada".to_string(),
            })
        }
    });

    let _first = setup.mount().0;
    let _second = setup.mount().0;

    assert_eq!(runs.get(), 2);
}

#[test]
fn disposing_a_mount_stops_the_effects_its_factory_created() {
    let baseline = count();
    let log = Rc::new(RefCell::new(Vec::new()));
    // External state: created outside the mount, so it lives in the root
    // scope and keeps changing while the mount comes and goes. The factory
    // is 'static, so it owns its own handle to the trigger.
    let mut trigger = trigger::Reactive::new(Trigger { value: 0 });
    let setup_trigger = trigger.clone();

    let setup = ReactiveSetup::new({
        let log = Rc::clone(&log);
        move || {
            let person = person::Reactive::new(Person {
                name: "Ada".to_string(),
            });
            let log = Rc::clone(&log); // the factory is Fn: clone per call
            let observed = person.clone(); // the effect keeps its own handle
            let trigger = setup_trigger.clone();
            effect(move || {
                log.borrow_mut()
                    .push(format!("{}{}", *observed.get_name(), *trigger.get_value()));
            });
            person
        }
    });

    let (_person, scope) = setup.mount();
    assert_eq!(*log.borrow(), vec!["Ada0".to_string()]);

    trigger.change_value(|value| *value = 1);
    assert_eq!(
        *log.borrow(),
        vec!["Ada0".to_string(), "Ada1".to_string()],
        "the factory's effect re-runs while the mount lives"
    );

    scope.dispose();
    trigger.change_value(|value| *value = 2);
    assert_eq!(
        *log.borrow(),
        vec!["Ada0".to_string(), "Ada1".to_string()],
        "a disposed mount must not re-run its effects"
    );
    assert!(
        count().0 > baseline.0,
        "the trigger still lives in the root scope"
    );
}

#[test]
fn disposing_one_mount_leaves_its_siblings_working() {
    let baseline = count();
    let setup = person_setup();

    let (mut first, first_scope) = setup.mount();
    let (mut second, _second_scope) = setup.mount();

    first.change_name(|name| *name = "Grace".to_string());
    assert_eq!(*first.get_greeting(), "Hello, Grace!");
    assert_eq!(*second.get_greeting(), "Hello, Ada!");

    let during = count();
    first_scope.dispose();
    assert!(count().0 < during.0, "the disposed mount left the graph");
    assert!(count().0 > baseline.0, "the sibling mount is still there");

    second.change_name(|name| *name = "Hopper".to_string());
    assert_eq!(*second.get_greeting(), "Hello, Hopper!");
}

#[test]
fn cloning_a_setup_shares_its_factory() {
    let setup = person_setup();
    let clone = setup.clone();

    let (first, _first_scope) = setup.mount();
    let (mut second, _second_scope) = clone.mount();

    assert_eq!(*first.get_greeting(), "Hello, Ada!");

    second.change_name(|name| *name = "Grace".to_string());
    assert_eq!(*second.get_greeting(), "Hello, Grace!");
    assert_eq!(
        *first.get_greeting(),
        "Hello, Ada!",
        "instances stay independent"
    );
}
