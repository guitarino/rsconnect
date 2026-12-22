//! Two-way inert syncing: every `#[reactive]` struct gains
//! `rsconnect::InertSync<Struct>` for its `Reactive`, carrying the same
//! per-field `TypeIdentity: Clone` bounds — and the struct's own
//! where-clause predicates — as the `Into<Struct> for &Reactive`
//! conversion. `sync_from` pushes an inert object's field values into the
//! signals; `sync_to` pulls the reactive object's field values out into an
//! inert object. Both directions only read/write existing signals, so
//! syncing adds no reactive nodes.

use rsconnect::{InertSync, effect};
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

trait Seal: ToString + 'static {}
impl Seal for String {}

#[reactive(sealed_doc)]
struct SealedDoc<T>
where
    T: Seal,
{
    title: String,
    seal: T,
}

/// `sync_from` pushes every inert field value into the corresponding
/// signal, and adds no reactive nodes of its own.
#[test]
fn sync_from_copies_inert_values_into_signals() {
    let baseline = rsconnect::count();
    let mut b = contract::Reactive::new(Contract {
        item_price_dollar: 20.0,
        items_sold: 6,
        name: "Squid Games".to_string(),
    });

    let mut inert: Contract = (&b).into();
    inert.item_price_dollar = 30.0;
    inert.items_sold = 9;
    inert.name = "Hunger Games".to_string();

    let before_sync = rsconnect::count();
    b.sync_from(&inert);
    assert_eq!(rsconnect::count(), before_sync);

    assert_eq!(*b.get_item_price_dollar(), 30.0);
    assert_eq!(*b.get_items_sold(), 9);
    assert_eq!(*b.get_name(), "Hunger Games");

    drop(b);
    assert_eq!(rsconnect::count(), baseline);
}

/// `sync_to` pulls every field value out of its signal into the inert
/// object, and adds no reactive nodes of its own.
#[test]
fn sync_to_copies_reactive_values_into_inert() {
    let baseline = rsconnect::count();
    let mut b = contract::Reactive::new(Contract {
        item_price_dollar: 20.0,
        items_sold: 6,
        name: "Squid Games".to_string(),
    });
    let mut inert: Contract = (&b).into();

    b.change_item_price_dollar(|val| *val = 30.0);
    b.change_items_sold(|val| *val = 9);
    b.change_name(|name| *name = "Hunger Games".to_string());

    let before_sync = rsconnect::count();
    b.sync_to(&mut inert);
    assert_eq!(rsconnect::count(), before_sync);

    assert_eq!(inert.item_price_dollar, 30.0);
    assert_eq!(inert.items_sold, 9);
    assert_eq!(inert.name, "Hunger Games");

    drop(b);
    assert_eq!(rsconnect::count(), baseline);
}

/// Each direction moves only its own fields: syncing one way leaves the
/// other side untouched until the opposite sync runs.
#[test]
fn sync_directions_are_independent() {
    let mut b = contract::Reactive::new(Contract {
        item_price_dollar: 20.0,
        items_sold: 6,
        name: "Squid Games".to_string(),
    });
    let mut inert: Contract = (&b).into();

    inert.item_price_dollar = 30.0;
    assert_eq!(*b.get_item_price_dollar(), 20.0);

    b.change_items_sold(|val| *val = 9);
    assert_eq!(inert.items_sold, 6);

    // sync_from overwrites every field from the inert side, including
    // fields the reactive object had moved past.
    b.sync_from(&inert);
    assert_eq!(*b.get_item_price_dollar(), 30.0);
    assert_eq!(*b.get_items_sold(), 6);

    b.sync_to(&mut inert);
    assert_eq!(inert.item_price_dollar, 30.0);
    assert_eq!(inert.items_sold, 6);
}

/// `sync_from` batches its field writes into one propagation pass: an
/// effect observes a single consistent state and flushes once per sync,
/// never seeing a half-synced object.
#[test]
fn sync_from_batches_into_one_propagation_pass() {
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
            runs.set(runs.get() + 1);
            // Reads every synced field: unbatched writes would let it
            // observe a half-synced state between notifications.
            let _ = (
                *b.get_item_price_dollar(),
                *b.get_items_sold(),
                &*b.get_name(),
            );
        }
    });
    assert_eq!(runs.get(), 1); // ran once on creation

    let mut inert: Contract = (&b).into();
    inert.item_price_dollar = 30.0;
    inert.items_sold = 9;
    inert.name = "Hunger Games".to_string();

    b.sync_from(&inert);
    assert_eq!(runs.get(), 2); // one flush for the whole sync

    handle.dispose();
    drop(b);
}

/// `sync_to` only reads signals and writes plain struct fields, so it
/// notifies nothing: effects stay quiet across a sync back to inert.
#[test]
fn sync_to_notifies_nothing() {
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
            runs.set(runs.get() + 1);
            let _ = (*b.get_item_price_dollar(), *b.get_items_sold());
        }
    });

    let mut inert: Contract = (&b).into();
    b.change_item_price_dollar(|val| *val = 30.0); // notifies: one flush
    assert_eq!(runs.get(), 2);

    b.sync_to(&mut inert); // reads only: nothing flushes
    assert_eq!(runs.get(), 2);

    handle.dispose();
    drop(b);
}

/// Generic parameters work as field types: the sync impl is available for
/// every instantiation whose field types are Clone.
#[test]
fn sync_with_generic_fields() {
    let mut owned = person::Reactive::new(Person {
        name: "John Snow".to_string(),
        address: "The Wall".to_string(),
    });
    let owned_inert: Person<String> = Person {
        name: "John Smith".to_string(),
        address: "Winterfell".to_string(),
    };
    owned.sync_from(&owned_inert);
    assert_eq!(*owned.get_name(), "John Smith");
    assert_eq!(*owned.get_address(), "Winterfell");

    let mut borrowed = person::Reactive::new(Person {
        name: "John Snow".to_string(),
        address: "The Wall",
    });
    let mut borrowed_inert: Person<&'static str> = Person {
        name: "Jon".to_string(),
        address: "Winterfell",
    };
    borrowed.sync_from(&borrowed_inert);
    assert_eq!(*borrowed.get_name(), "Jon");
    assert_eq!(*borrowed.get_address(), "Winterfell");

    borrowed.sync_to(&mut borrowed_inert);
    assert_eq!(borrowed_inert.name, "Jon");
    assert_eq!(borrowed_inert.address, "Winterfell");
}

/// Nested reactive fields sync shallowly, mirroring the `Into` conversion:
/// the inert side ends up holding the same live reactive object, not a copy.
#[test]
fn nested_reactive_field_syncs_shallowly() {
    let baseline = rsconnect::count();
    let mut b = business::Reactive::new(Business {
        label: "original".to_string(),
        sales: business_sales::Reactive::new(BusinessSales {
            item_price_dollar: 20.0,
            items_sold: 6,
        }),
    });

    let mut inert: Business = (&b).into();
    b.sync_to(&mut inert);
    assert_eq!(inert.label, "original");

    // The synced nested field is the same live object on both sides.
    inert.sales.change_item_price_dollar(|val| *val = 42.0);
    assert_eq!(*b.get_sales().get_item_price_dollar(), 42.0);

    b.change_label(|label| *label = "updated".to_string());
    b.sync_to(&mut inert);
    assert_eq!(inert.label, "updated");

    drop(inert);
    drop(b);
    assert_eq!(rsconnect::count(), baseline);
}

/// A struct's own where-clause predicates are merged into the sync impl's
/// where clause: it resolves for instantiations satisfying them.
#[test]
fn sync_merges_the_struct_where_clause() {
    let mut doc = sealed_doc::Reactive::new(SealedDoc {
        title: "Manifesto".to_string(),
        seal: "signed".to_string(),
    });

    let mut inert: SealedDoc<String> = SealedDoc {
        title: "Updated Manifesto".to_string(),
        seal: "countersigned".to_string(),
    };
    doc.sync_from(&inert);
    assert_eq!(*doc.get_title(), "Updated Manifesto");
    assert_eq!(*doc.get_seal(), "countersigned");

    doc.change_title(|title| *title = "Final Manifesto".to_string());
    doc.sync_to(&mut inert);
    assert_eq!(inert.title, "Final Manifesto");
    assert_eq!(inert.seal, "countersigned");
}
