//! Shallow clone back into an inert data structure: every `#[reactive]`
//! struct gains `Into<Struct> for &Reactive`, which reads each field's
//! signal and copies the value into the plain struct form. Ordinary field
//! values are copied out of the graph (later changes to the original stay
//! invisible in the copy); nested reactive fields are shared shallowly: the
//! inert copy holds the same live reactive object. The conversion carries a
//! struct's own where-clause predicates through to its impl.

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

/// Every field is read out of its signal at conversion time: the inert
/// struct holds the current values, and cloning adds no reactive nodes.
#[test]
fn clone_copies_current_values() {
    let baseline = rsconnect::count();
    let mut b = contract::Reactive::new(Contract {
        item_price_dollar: 20.0,
        items_sold: 6,
        name: "Squid Games".to_string(),
    });

    b.change_item_price_dollar(|val| *val = 30.0);

    // Cloning reads signals out of the graph; it adds no reactive nodes.
    let before_clone = rsconnect::count();
    let inert: Contract = (&b).into();
    assert_eq!(rsconnect::count(), before_clone);

    assert_eq!(inert.item_price_dollar, 30.0);
    assert_eq!(inert.items_sold, 6);
    assert_eq!(inert.name, "Squid Games");

    drop(b);
    assert_eq!(rsconnect::count(), baseline);
}

/// The clone is a snapshot: changes made after the conversion stay out of
/// the inert copy, while the reactive object keeps seeing its own state.
#[test]
fn clone_is_a_snapshot_later_changes_stay_out() {
    let mut b = contract::Reactive::new(Contract {
        item_price_dollar: 20.0,
        items_sold: 6,
        name: "Squid Games".to_string(),
    });

    let inert: Contract = (&b).into();

    b.change_items_sold(|val| *val = 99);
    b.change_name(|name| *name = "Hunger Games".to_string());

    assert_eq!(inert.items_sold, 6);
    assert_eq!(inert.name, "Squid Games");
    assert_eq!(*b.get_items_sold(), 99);
    assert_eq!(*b.get_name(), "Hunger Games");
}

/// Generic parameters work as field types: the conversion is available for
/// every instantiation whose field types are Clone.
#[test]
fn clone_with_generic_fields() {
    let mut owned = person::Reactive::new(Person {
        name: "John Snow".to_string(),
        address: "The Wall".to_string(),
    });
    owned.change_name(|name| *name = "John Smith".to_string());

    let inert: Person<String> = (&owned).into();
    assert_eq!(inert.name, "John Smith");
    assert_eq!(inert.address, "The Wall");

    let borrowed = person::Reactive::new(Person {
        name: "John Snow".to_string(),
        address: "The Wall",
    });
    let inert: Person<&'static str> = (&borrowed).into();
    assert_eq!(inert.name, "John Snow");
    assert_eq!(inert.address, "The Wall");
}

/// Nested reactive fields are shared, not copied: the inert struct holds the
/// same live reactive object, and mutating through either side is visible on
/// the other.
#[test]
fn nested_reactive_field_is_shared_shallowly() {
    let baseline = rsconnect::count();
    let mut b = business::Reactive::new(Business {
        label: "original".to_string(),
        sales: business_sales::Reactive::new(BusinessSales {
            item_price_dollar: 20.0,
            items_sold: 6,
        }),
    });

    b.change_label(|label| *label = "updated".to_string());
    b.get_mut_sales()
        .into_borrow()
        .change_item_price_dollar(|val| *val = 30.0);

    let mut inert: Business = (&b).into();

    assert_eq!(inert.label, "updated");
    assert_eq!(*inert.sales.get_item_price_dollar(), 30.0);

    inert.sales.change_item_price_dollar(|val| *val = 42.0);
    assert_eq!(*b.get_sales().get_item_price_dollar(), 42.0);

    drop(inert);
    drop(b);
    assert_eq!(rsconnect::count(), baseline);
}

/// A struct's own where-clause predicates are merged into the conversion's
/// where clause: the impl resolves for instantiations satisfying them.
#[test]
fn clone_merges_the_struct_where_clause() {
    let mut doc = sealed_doc::Reactive::new(SealedDoc {
        title: "Manifesto".to_string(),
        seal: "signed".to_string(),
    });
    doc.change_title(|title| *title = "Updated Manifesto".to_string());

    let inert: SealedDoc<String> = (&doc).into();
    assert_eq!(inert.title, "Updated Manifesto");
    assert_eq!(inert.seal, "signed");
}
