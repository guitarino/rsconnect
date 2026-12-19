use rsconnect::{count, effect, on_cleanup, scope};
use rsconnect_macros::{reactive, reactive_derived};

#[reactive(item, item_derived)]
struct Item {
    a: i32,
    b: i32,
}

#[reactive_derived(item_derived, item)]
trait ItemDerived {
    fn c(&self) -> i32 {
        *self.get_a() + *self.get_b()
    }
}

#[test]
fn item_effects_work() {
    let mut b = item::Reactive::new(Item { a: 100, b: 200 });

    let l = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));

    effect({
        let b = b.clone();
        let l = l.clone();
        move || {
            l.borrow_mut().push(*b.get_c());
        }
    });

    assert_eq!(*l.borrow(), vec![300]);

    b.change_a(|a| *a = 200);

    assert_eq!(*l.borrow(), vec![300, 400]);
}

#[test]
fn disposed_effect_handle_stops_firing() {
    let mut b = item::Reactive::new(Item { a: 100, b: 200 });

    let l = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));

    let eff = effect({
        let b = b.clone();
        let l = l.clone();
        move || {
            l.borrow_mut().push(*b.get_c());
        }
    });

    assert_eq!(*l.borrow(), vec![300]);

    eff.dispose();
    b.change_a(|a| *a = 200);

    assert_eq!(*l.borrow(), vec![300]);
}

#[test]
fn effect_in_user_scope_stops_on_scope_dispose() {
    let mut b = item::Reactive::new(Item { a: 100, b: 200 });

    let l = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));

    // The effect is created while the user scope is current, so the scope
    // owns it: disposing the scope disposes the effect.
    let scope_handle = scope({
        let b = b.clone();
        let l = l.clone();
        move || {
            effect({
                let b = b.clone();
                let l = l.clone();
                move || {
                    l.borrow_mut().push(*b.get_c());
                }
            });
        }
    });

    assert_eq!(*l.borrow(), vec![300]);

    b.change_a(|a| *a = 200);

    assert_eq!(*l.borrow(), vec![300, 400]);

    scope_handle.dispose();
    b.change_a(|a| *a = 300);

    assert_eq!(*l.borrow(), vec![300, 400]);
}

#[test]
fn nested_user_scopes_dispose_effects_together() {
    let mut b = item::Reactive::new(Item { a: 100, b: 200 });

    let l = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));

    let outer = scope({
        let b = b.clone();
        let l = l.clone();
        move || {
            scope({
                let b = b.clone();
                let l = l.clone();
                move || {
                    effect({
                        let b = b.clone();
                        let l = l.clone();
                        move || {
                            l.borrow_mut().push(*b.get_c());
                        }
                    });
                }
            });
        }
    });

    assert_eq!(*l.borrow(), vec![300]);

    b.change_a(|a| *a = 200);

    assert_eq!(*l.borrow(), vec![300, 400]);

    // Disposing the outer scope disposes the inner scope and its effect.
    outer.dispose();
    b.change_a(|a| *a = 300);

    assert_eq!(*l.borrow(), vec![300, 400]);
}

#[test]
fn reactive_and_effect_created_in_user_scope_clean_up_together() {
    let baseline = count();
    let l = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));

    let scope_handle = scope({
        let l = l.clone();
        move || {
            // The reactive object and the effect are both owned by the user
            // scope. The effect holds the object's last reference past the
            // purge of itself, so its Drop re-enters disposal mid-purge and
            // is deferred by the re-entrancy guard.
            let mut b = item::Reactive::new(Item { a: 1, b: 2 });
            effect({
                let b = b.clone();
                let l = l.clone();
                move || {
                    l.borrow_mut().push(*b.get_c());
                }
            });

            assert_eq!(*l.borrow(), vec![3]);

            b.change_a(|a| *a = 10);

            assert_eq!(*l.borrow(), vec![3, 12]);
        }
    });

    // Same assertion as inside the closure: proves the scope body actually
    // ran and produced these pushes before we dispose it.
    assert_eq!(*l.borrow(), vec![3, 12]);

    scope_handle.dispose();

    assert_eq!(count(), baseline);
}

#[test]
fn effects_recreated_per_run_do_not_accumulate() {
    let mut b = item::Reactive::new(Item { a: 100, b: 200 });

    let l = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
    let runs = std::rc::Rc::new(std::cell::Cell::new(0));

    // The outer effect tracks `a` and recreates an inner effect on every
    // run; the inner effect from the previous run is disposed, so each
    // change pushes exactly one value.
    effect({
        let b = b.clone();
        let l = l.clone();
        let runs = runs.clone();
        move || {
            runs.set(runs.get() + 1);
            let _tracked = b.get_a();
            effect({
                let b = b.clone();
                let l = l.clone();
                move || {
                    l.borrow_mut().push(*b.get_c());
                }
            });
        }
    });

    assert_eq!(*l.borrow(), vec![300]);

    b.change_a(|a| *a = 200);

    assert_eq!(*l.borrow(), vec![300, 400]);
    assert_eq!(runs.get(), 2);
}

#[test]
fn on_cleanup_callbacks_run_lifo_on_scope_dispose() {
    let log = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));

    let scope_handle = scope({
        let log = log.clone();
        move || {
            on_cleanup({
                let log = log.clone();
                move || log.borrow_mut().push(1)
            });
            on_cleanup({
                let log = log.clone();
                move || log.borrow_mut().push(2)
            });
            on_cleanup({
                let log = log.clone();
                move || log.borrow_mut().push(3)
            });
        }
    });

    assert!(log.borrow().is_empty());

    scope_handle.dispose();

    // Last registered, first called.
    assert_eq!(*log.borrow(), vec![3, 2, 1]);
}

#[test]
fn on_cleanup_in_effect_runs_on_rebuild_and_dispose() {
    let mut b = item::Reactive::new(Item { a: 100, b: 200 });

    let log = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));

    let eff = effect({
        let b = b.clone();
        let log = log.clone();
        move || {
            let a = *b.get_a();
            log.borrow_mut().push(format!("setup {}", a));
            on_cleanup({
                let log = log.clone();
                move || log.borrow_mut().push(format!("cleanup {}", a))
            });
        }
    });

    assert_eq!(*log.borrow(), vec!["setup 100"]);

    b.change_a(|a| *a = 200);

    // An effect's cleanup callbacks fire at the end of each execution
    // session: the re-run tears the previous session down before setting
    // up again.
    assert_eq!(*log.borrow(), vec!["setup 100", "cleanup 100", "setup 200"]);

    eff.dispose();

    assert_eq!(
        *log.borrow(),
        vec!["setup 100", "cleanup 100", "setup 200", "cleanup 200"]
    );
}

#[test]
fn nested_on_cleanup_runs_deepest_first() {
    let log = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));

    let scope_handle = scope({
        let log = log.clone();
        move || {
            on_cleanup({
                let log = log.clone();
                move || log.borrow_mut().push("outer-1")
            });
            scope({
                let log = log.clone();
                move || {
                    on_cleanup({
                        let log = log.clone();
                        move || log.borrow_mut().push("inner-1")
                    });
                    effect({
                        let log = log.clone();
                        move || {
                            on_cleanup({
                                let log = log.clone();
                                move || log.borrow_mut().push("effect-1")
                            });
                        }
                    });
                }
            });
            on_cleanup({
                let log = log.clone();
                move || log.borrow_mut().push("outer-2")
            });
        }
    });

    scope_handle.dispose();

    // Deepest scope first (the effect's callback), then LIFO within each
    // scope: effect-1, inner-1, then the outer scope's own callbacks in
    // reverse registration order.
    assert_eq!(
        *log.borrow(),
        vec!["effect-1", "inner-1", "outer-2", "outer-1"]
    );
}

#[test]
fn disposing_outer_effect_disposes_nested_effect() {
    let mut b = item::Reactive::new(Item { a: 100, b: 200 });

    let log = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));

    // The outer effect tracks `a` and creates an inner effect observing the
    // derived value; the inner effect registers a cleanup callback.
    let outer = effect({
        let b = b.clone();
        let log = log.clone();
        move || {
            let _tracked = *b.get_a();
            effect({
                let b = b.clone();
                let log = log.clone();
                move || {
                    log.borrow_mut().push(format!("inner setup {}", *b.get_c()));
                    on_cleanup({
                        let log = log.clone();
                        move || log.borrow_mut().push("inner cleanup".to_string())
                    });
                }
            });
        }
    });

    assert_eq!(*log.borrow(), vec!["inner setup 300"]);

    // The inner effect re-runs on its OWN dependency (the derived value).
    // An effect's cleanup callbacks fire at the end of each execution
    // session — re-runs included — so the previous session tears down
    // before the new one sets up.
    b.change_b(|v| *v = 300);

    assert_eq!(
        *log.borrow(),
        vec![
            "inner setup 300".to_string(),
            "inner cleanup".to_string(),
            "inner setup 400".to_string()
        ]
    );

    // Disposing the outer effect disposes the nested inner effect, firing
    // its cleanup callback one last time.
    outer.dispose();

    assert_eq!(
        *log.borrow(),
        vec![
            "inner setup 300".to_string(),
            "inner cleanup".to_string(),
            "inner setup 400".to_string(),
            "inner cleanup".to_string()
        ]
    );

    // Both effects are gone: changes trigger nothing and panic nowhere.
    b.change_a(|a| *a = 1);
    b.change_b(|v| *v = 2);

    assert_eq!(
        *log.borrow(),
        vec![
            "inner setup 300".to_string(),
            "inner cleanup".to_string(),
            "inner setup 400".to_string(),
            "inner cleanup".to_string()
        ]
    );
}
