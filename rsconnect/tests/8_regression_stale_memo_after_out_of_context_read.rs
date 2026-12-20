//! Regression: a tracked read of a memo's dependency, performed outside any
//! effect context between a mutation and the next memo read, used to make the
//! memo return its stale cached value for exactly one cycle.
//!
//! Root cause (samara-signals 0.2.1): a write marks the signal DIRTY and the
//! memo PENDING, and the memo's stale check resolves PENDING only through the
//! signal's DIRTY bit. A tracked read outside any tracking context consumes
//! that bit without registering a dependency and without paying the
//! invalidation forward, so the memo serves its cache. rsconnect now performs
//! such reads untracked.

use rsconnect::{memo, signal};
use rsconnect_macros::{reactive, reactive_derived};

#[reactive(business, business_derived)]
struct Business {
    item_price_dollar: f32,
    items_sold: u32,
}

#[reactive_derived(business_derived, business)]
trait BusinessDerived {
    fn total_revenue_dollar(&self) -> f32 {
        (*self.get_items_sold() as f32) * *self.get_item_price_dollar()
    }
}

#[test]
fn derived_goes_stale_after_tracked_field_read_between() {
    let mut business = business::Reactive::new(Business {
        item_price_dollar: 20.0,
        items_sold: 6,
    });

    assert_eq!(*business.get_total_revenue_dollar(), 120.0); // primes the memo

    business.change_item_price_dollar(|price| *price = 30.0);
    assert_eq!(*business.get_total_revenue_dollar(), 180.0);

    business.change_item_price_dollar(|price| *price = 40.0);
    assert_eq!(*business.get_item_price_dollar(), 40.0); // trigger: tracked read outside any effect
    assert_eq!(*business.get_total_revenue_dollar(), 240.0);

    // Before the fix this was the one lost cycle; the next mutation recovers.
    business.change_item_price_dollar(|price| *price = 50.0);
    assert_eq!(*business.get_total_revenue_dollar(), 300.0);
}

#[test]
fn raw_memo_goes_stale_after_tracked_dependency_read() {
    let price = signal(20.0f32);
    let sold = signal(6u32);
    let revenue = memo(move || (sold.get() as f32) * price.get());

    assert_eq!(revenue.get(), 120.0); // primes the memo

    price.update(|p| *p = 30.0);
    assert_eq!(revenue.get(), 180.0);

    price.update(|p| *p = 40.0);
    assert_eq!(price.get(), 40.0); // trigger: tracked read outside any effect
    assert_eq!(revenue.get(), 240.0);

    price.update(|p| *p = 50.0);
    assert_eq!(revenue.get(), 300.0);
}

#[test]
fn no_intervening_read_invalidates_correctly() {
    let price = signal(20.0f32);
    let sold = signal(6u32);
    let revenue = memo(move || (sold.get() as f32) * price.get());

    assert_eq!(revenue.get(), 120.0);
    price.update(|p| *p = 30.0);
    assert_eq!(revenue.get(), 180.0);
    price.update(|p| *p = 40.0);
    assert_eq!(revenue.get(), 240.0);
    price.update(|p| *p = 50.0);
    assert_eq!(revenue.get(), 300.0);
}

#[test]
fn untracked_and_unrelated_reads_do_not_trigger() {
    // Untracked intervening read.
    let price = signal(20.0f32);
    let sold = signal(6u32);
    let revenue = memo(move || (sold.get() as f32) * price.get());
    assert_eq!(revenue.get(), 120.0);
    price.update(|p| *p = 30.0);
    assert_eq!(revenue.get(), 180.0);
    price.update(|p| *p = 40.0);
    assert_eq!(price.get_untracked(), 40.0);
    assert_eq!(revenue.get(), 240.0);

    // Tracked read of an unrelated signal.
    let price2 = signal(20.0f32);
    let sold2 = signal(6u32);
    let other = signal(99.0f32);
    let revenue2 = memo(move || (sold2.get() as f32) * price2.get());
    assert_eq!(revenue2.get(), 120.0);
    price2.update(|p| *p = 30.0);
    assert_eq!(revenue2.get(), 180.0);
    price2.update(|p| *p = 40.0);
    assert_eq!(other.get(), 99.0);
    assert_eq!(revenue2.get(), 240.0);
}
