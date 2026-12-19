use rsconnect::effect;
use std::{cell::RefCell, rc::Rc};

mod parent_1 {
    use super::shared_derived;
    use rsconnect_macros::reactive;

    #[reactive(item_1, super::shared_derived::item_derived)]
    pub struct Item1 {
        pub a: i32,
        pub b: i32,
    }
}

mod parent_2 {
    use super::shared_derived;
    use rsconnect_macros::{reactive, reactive_derived};

    #[reactive(item_2, item_derived_ab, shared_derived::item_derived)]
    pub struct Item2 {
        pub seed: i32,
    }

    #[reactive_derived(item_derived_ab, item_2)]
    pub trait ItemDerivedAB {
        fn a(&self) -> i32 {
            self.get_seed().pow(2)
        }
        fn b(&self) -> i32 {
            self.get_seed().pow(3)
        }
    }
}

mod shared_derived {
    use super::{parent_1, parent_2};
    use parent_2::ItemDerivedAB;
    use rsconnect_macros::reactive_derived;

    #[reactive_derived(item_derived, parent_1::item_1, parent_2::item_2)]
    pub trait ItemDerived {
        fn c(&self) -> i32 {
            *self.get_a() + *self.get_b()
        }
    }
}

#[test]
fn item_1_derived_updates() {
    use shared_derived::ItemDerived;

    let mut i1 = parent_1::item_1::Reactive::new(parent_1::Item1 { a: 2, b: 3 });

    let l = Rc::new(RefCell::new(Vec::new()));

    effect({
        let i1 = i1.clone();
        let l = l.clone();
        move || {
            l.borrow_mut().push(*i1.get_c());
        }
    });

    assert_eq!(*l.borrow(), vec![5]);

    i1.change_a(|a| *a = 4);

    assert_eq!(*l.borrow(), vec![5, 7]);
}

#[test]
fn item_2_derived_uses_own_and_nested_derived() {
    use parent_2::ItemDerivedAB;
    use shared_derived::ItemDerived;

    let mut i2 = parent_2::item_2::Reactive::new(parent_2::Item2 { seed: 3 });

    // a = seed^2, b = seed^3 (from item_derived_ab), c = a + b (from
    // item_derived, reading the other module's derived getters).
    assert_eq!(*i2.get_a(), 9);
    assert_eq!(*i2.get_b(), 27);
    assert_eq!(*i2.get_c(), 36);

    i2.change_seed(|s| *s = 2);

    assert_eq!(*i2.get_a(), 4);
    assert_eq!(*i2.get_b(), 8);
    assert_eq!(*i2.get_c(), 12);
}

#[test]
fn shared_derived_module_instances_are_independent() {
    use shared_derived::ItemDerived;

    let i1 = parent_1::item_1::Reactive::new(parent_1::Item1 { a: 2, b: 3 });
    let mut i2 = parent_2::item_2::Reactive::new(parent_2::Item2 { seed: 3 });

    let l = Rc::new(RefCell::new(Vec::new()));

    effect({
        let i2 = i2.clone();
        let l = l.clone();
        move || {
            l.borrow_mut().push(*i2.get_c());
        }
    });

    assert_eq!(*l.borrow(), vec![36]);
    assert_eq!(*i1.get_c(), 5);

    i2.change_seed(|s| *s = 4);

    assert_eq!(*l.borrow(), vec![36, 80]);
    // The item_1 instance is untouched by changes to item_2.
    assert_eq!(*i1.get_c(), 5);
}
