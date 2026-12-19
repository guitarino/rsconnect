use rsconnect::effect;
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

    // No explicit effect.dispose() here on purpose: the effect holds the
    // last strong reference to the reactive object past the end of the test,
    // so its Drop would otherwise run during thread-local destruction. The
    // rsconnect thread-exit cleanup (see src/dispose.rs) disposes the graph
    // while the reactive system is still alive, so this stays panic-free.
}
