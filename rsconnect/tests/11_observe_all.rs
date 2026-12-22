//! Whole-object observation: every `#[reactive]` struct gains
//! `rsconnect::Observe`, whose `observe_all(&self)` performs a tracked read
//! of every field's signal. Called inside an effect, it subscribes that
//! effect to the entire object — the natural way to save or sync whole
//! objects whenever any field changes, often paired with `sync_to` or the
//! `Into` conversion.

use rsconnect::{InertSync, Observe, effect, run_action};
use rsconnect_macros::reactive;

#[reactive(contract)]
struct Contract {
    item_price_dollar: f32,
    items_sold: u32,
    name: String,
}

#[reactive(person)]
struct Person<Address: ToString + 'static> {
    name: String,
    address: Address,
}

#[reactive(business_sales)]
struct BusinessSales {
    item_price_dollar: f32,
    items_sold: u32,
}

#[reactive(business)]
struct Business {
    label: String,
    sales: business_sales::Reactive,
}

/// The effect subscribes to every field of the object: changing any one of
/// them re-runs it.
#[test]
fn observe_all_subscribes_to_every_field() {
    let baseline = rsconnect::count();
    let mut b = contract::Reactive::new(Contract {
        item_price_dollar: 20.0,
        items_sold: 6,
        name: "Squid Games".to_string(),
    });

    let runs = std::rc::Rc::new(std::cell::Cell::new(0));
    let handle = effect({
        let b = b.clone();
        let runs = runs.clone();
        move || {
            b.observe_all();
            runs.set(runs.get() + 1);
        }
    });
    assert_eq!(runs.get(), 1);

    b.change_item_price_dollar(|val| *val = 30.0);
    assert_eq!(runs.get(), 2);

    b.change_items_sold(|val| *val = 9);
    assert_eq!(runs.get(), 3);

    b.change_name(|name| *name = "Hunger Games".to_string());
    assert_eq!(runs.get(), 4);

    handle.dispose();
    drop(b);
    assert_eq!(rsconnect::count(), baseline);
}

/// Observation covers one object instance: another reactive of the same
/// type stays invisible to the effect.
#[test]
fn observe_all_covers_only_its_own_object() {
    let mut observed = contract::Reactive::new(Contract {
        item_price_dollar: 20.0,
        items_sold: 6,
        name: "Squid Games".to_string(),
    });
    let mut other = contract::Reactive::new(Contract {
        item_price_dollar: 20.0,
        items_sold: 6,
        name: "The Hunger Games".to_string(),
    });

    let runs = std::rc::Rc::new(std::cell::Cell::new(0));
    let handle = effect({
        let observed = observed.clone();
        let runs = runs.clone();
        move || {
            observed.observe_all();
            runs.set(runs.get() + 1);
        }
    });
    assert_eq!(runs.get(), 1);

    other.change_items_sold(|val| *val = 9);
    assert_eq!(runs.get(), 1); // not observed: no re-run

    observed.change_items_sold(|val| *val = 9);
    assert_eq!(runs.get(), 2);

    handle.dispose();
    drop(observed);
    drop(other);
}

/// The intended pairing: inside an effect, observe the whole object and
/// save it with `sync_to` into an inert snapshot whenever any field
/// changes.
#[test]
fn observe_all_saves_whole_objects_in_effects() {
    let mut b = contract::Reactive::new(Contract {
        item_price_dollar: 20.0,
        items_sold: 6,
        name: "Squid Games".to_string(),
    });

    let saved = std::rc::Rc::new(std::cell::RefCell::new(Contract {
        item_price_dollar: 0.0,
        items_sold: 0,
        name: String::new(),
    }));
    let handle = effect({
        let b = b.clone();
        let saved = saved.clone();
        move || {
            b.observe_all();
            InertSync::sync_to(&b, &mut *saved.borrow_mut());
        }
    });
    assert_eq!(saved.borrow().items_sold, 6);

    b.change_items_sold(|val| *val = 9);
    assert_eq!(saved.borrow().items_sold, 9);

    b.change_name(|name| *name = "Hunger Games".to_string());
    assert_eq!(saved.borrow().name, "Hunger Games");

    handle.dispose();
    drop(b);
}

/// Generic parameters work as field types: observation is available for
/// every instantiation, with no extra bounds beyond the struct's own.
#[test]
fn observe_all_with_generic_fields() {
    let mut owned = person::Reactive::new(Person {
        name: "John Snow".to_string(),
        address: "The Wall".to_string(),
    });

    let runs = std::rc::Rc::new(std::cell::Cell::new(0));
    let handle = effect({
        let owned = owned.clone();
        let runs = runs.clone();
        move || {
            owned.observe_all();
            runs.set(runs.get() + 1);
        }
    });
    assert_eq!(runs.get(), 1);

    owned.change_address(|address| *address = "Winterfell".to_string());
    assert_eq!(runs.get(), 2);

    handle.dispose();
    drop(owned);
}

/// A nested reactive field is observed as a handle: swapping the nested
/// object re-runs the effect, but changes inside the nested object do not
/// reach it through the parent's observation.
#[test]
fn observe_all_tracks_nested_fields_as_handles() {
    let baseline = rsconnect::count();
    let mut b = business::Reactive::new(Business {
        label: "original".to_string(),
        sales: business_sales::Reactive::new(BusinessSales {
            item_price_dollar: 20.0,
            items_sold: 6,
        }),
    });

    let runs = std::rc::Rc::new(std::cell::Cell::new(0));
    let handle = effect({
        let b = b.clone();
        let runs = runs.clone();
        move || {
            b.observe_all();
            runs.set(runs.get() + 1);
        }
    });
    assert_eq!(runs.get(), 1);

    // Changes inside the nested object stay invisible to the parent's
    // observation.
    b.get_mut_sales()
        .into_borrow()
        .change_item_price_dollar(|val| *val = 30.0);
    assert_eq!(runs.get(), 1);

    // Swapping the nested handle does re-run it.
    run_action(|| {
        b.change_sales(|sales| {
            *sales = business_sales::Reactive::new(BusinessSales {
                item_price_dollar: 50.0,
                items_sold: 2,
            });
        });
    });
    assert_eq!(runs.get(), 2);

    handle.dispose();
    drop(b);
    assert_eq!(rsconnect::count(), baseline);
}
