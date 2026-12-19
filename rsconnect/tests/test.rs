////// THIS WILL BE IN MAIN DATA MODULE

use rsconnect_macros::reactive_derived;

pub trait BusinessData: 'static {
    // `ToString + PartialEq + 'static` are required because the address is
    // memo-backed (samara memos need `T: PartialEq + 'static` for dirty checks).
    type Address: ToString + PartialEq + 'static;

    fn get_address(&self) -> Self::Address;
}

// #[reactive(business, business_derived -> <Data::Address>)]
// pub struct Business<Name: AsRef<str> + 'static, Data: BusinessData> {
//     pub item_price_dollar: f32,
//     pub items_sold: u32,
//     pub item_cost_dollar: f32,
//     pub items_produced: u32,
//     pub name: Name,
//     pub data: Data,
// }
pub struct Business<Name: AsRef<str> + 'static, Data: BusinessData> {
    pub item_price_dollar: f32,
    pub items_sold: u32,
    pub item_cost_dollar: f32,
    pub items_produced: u32,
    pub name: Name,
    pub data: Data,
}

pub mod business {
    use super::*;
    pub(super) struct ReactiveData<Name: AsRef<str> + 'static, Data: BusinessData> {
        signal_item_price_dollar: rsconnect::Signal<f32>,
        signal_items_sold: rsconnect::Signal<u32>,
        signal_item_cost_dollar: rsconnect::Signal<f32>,
        signal_items_produced: rsconnect::Signal<u32>,
        signal_name: rsconnect::Signal<Name>,
        signal_data: rsconnect::Signal<Data>,
        // Two-phase construction: the memos capture an `Rc` of this very
        // struct, which only exists after `ReactiveData` is built. The cell
        // starts empty and is filled once in `Reactive::new`, before any
        // reader can observe it. `OnceCell` (not `RefCell`) so `get()` hands
        // out a plain reference tied to the caller's borrow — derived guards
        // flow straight out of getters as honest `ComputedRef<'_, T>`.
        // Named `derived_<module>` so a reactive can carry several derived
        // items (one per `#[reactive_derived]` module).
        pub(super) derived_business_derived:
            std::cell::OnceCell<business_derived::Struct<Data::Address>>,
    }
    impl<Name: AsRef<str> + 'static, Data: BusinessData> ReactiveData<Name, Data> {
        pub(super) fn new(init: Business<Name, Data>) -> Self {
            Self {
                signal_item_price_dollar: rsconnect::signal(init.item_price_dollar),
                signal_items_sold: rsconnect::signal(init.items_sold),
                signal_item_cost_dollar: rsconnect::signal(init.item_cost_dollar),
                signal_items_produced: rsconnect::signal(init.items_produced),
                signal_name: rsconnect::signal(init.name),
                signal_data: rsconnect::signal(init.data),
                derived_business_derived: std::cell::OnceCell::new(),
            }
        }
        pub(super) fn get_item_price_dollar(&self) -> rsconnect::SignalReadGuard<'_, f32> {
            self.signal_item_price_dollar.read()
        }
        pub(super) fn get_items_sold(&self) -> rsconnect::SignalReadGuard<'_, u32> {
            self.signal_items_sold.read()
        }
        pub(super) fn get_item_cost_dollar(&self) -> rsconnect::SignalReadGuard<'_, f32> {
            self.signal_item_cost_dollar.read()
        }
        pub(super) fn get_items_produced(&self) -> rsconnect::SignalReadGuard<'_, u32> {
            self.signal_items_produced.read()
        }
        pub(super) fn get_name(&self) -> rsconnect::SignalReadGuard<'_, Name> {
            self.signal_name.read()
        }
        pub(super) fn get_data(&self) -> rsconnect::SignalReadGuard<'_, Data> {
            self.signal_data.read()
        }
        // `Signal::update` takes `&self` — mutation flows through the samara
        // graph, so the signal fields need no interior mutability at all.
        pub(super) fn change_item_price_dollar<F: Fn(&mut f32)>(&self, change: F) {
            self.signal_item_price_dollar.update(change)
        }
        pub(super) fn change_items_sold<F: Fn(&mut u32)>(&self, change: F) {
            self.signal_items_sold.update(change)
        }
        pub(super) fn change_item_cost_dollar<F: Fn(&mut f32)>(&self, change: F) {
            self.signal_item_cost_dollar.update(change)
        }
        pub(super) fn change_items_produced<F: Fn(&mut u32)>(&self, change: F) {
            self.signal_items_produced.update(change)
        }
        pub(super) fn change_name<F: Fn(&mut Name)>(&self, change: F) {
            self.signal_name.update(change)
        }
        pub(super) fn change_data<F: Fn(&mut Data)>(&self, change: F) {
            self.signal_data.update(change)
        }
    }
    pub struct Reactive<Name: AsRef<str> + 'static, Data: BusinessData> {
        // Stable identity: the memo closures hold `Rc` clones of the data,
        // so moving the `Reactive` (boxing it, storing it, etc.) never
        // invalidates a computation — the graph nodes live in the thread-local
        // reactive graph, and the data they read stays alive via the `Rc`.
        pub(super) inner: std::rc::Rc<ReactiveData<Name, Data>>,
    }
}

// Cheap clone: copies the `Rc` handle, never the data. The derived module
// holds these handles in its memo closures — the stable-identity link that
// survives moves of the `Reactive` itself.
impl<Name: AsRef<str> + 'static, Data: BusinessData> Clone for business::Reactive<Name, Data> {
    fn clone(&self) -> Self {
        Self {
            inner: std::rc::Rc::clone(&self.inner),
        }
    }
}

impl<Name: AsRef<str> + 'static, Data: BusinessData> business::Reactive<Name, Data> {
    pub fn new(init: Business<Name, Data>) -> Self {
        let reactive = Self {
            inner: std::rc::Rc::new(business::ReactiveData::new(init)),
        };
        // Double link, main -> derived side: hand the derived module a clone
        // of ourselves (phase 2 — the data exists before the memos can be
        // built), then store the built struct into the cell.
        let derived_business_derived = business_derived::Struct::new(reactive.clone());
        reactive
            .inner
            .derived_business_derived
            .set(derived_business_derived)
            .unwrap_or_else(|_| panic!("derived memos set once at construction"));
        reactive
    }
    pub fn get_item_price_dollar(&self) -> rsconnect::SignalReadGuard<'_, f32> {
        self.inner.get_item_price_dollar()
    }
    pub fn get_items_sold(&self) -> rsconnect::SignalReadGuard<'_, u32> {
        self.inner.get_items_sold()
    }
    pub fn get_item_cost_dollar(&self) -> rsconnect::SignalReadGuard<'_, f32> {
        self.inner.get_item_cost_dollar()
    }
    pub fn get_items_produced(&self) -> rsconnect::SignalReadGuard<'_, u32> {
        self.inner.get_items_produced()
    }
    pub fn get_name(&self) -> rsconnect::SignalReadGuard<'_, Name> {
        self.inner.get_name()
    }
    pub fn get_data(&self) -> rsconnect::SignalReadGuard<'_, Data> {
        self.inner.get_data()
    }
    pub fn change_item_price_dollar<F: Fn(&mut f32)>(&mut self, change: F) {
        self.inner.change_item_price_dollar(change)
    }
    pub fn change_items_sold<F: Fn(&mut u32)>(&mut self, change: F) {
        self.inner.change_items_sold(change)
    }
    pub fn change_item_cost_dollar<F: Fn(&mut f32)>(&mut self, change: F) {
        self.inner.change_item_cost_dollar(change)
    }
    pub fn change_items_produced<F: Fn(&mut u32)>(&mut self, change: F) {
        self.inner.change_items_produced(change)
    }
    pub fn change_name<F: Fn(&mut Name)>(&mut self, change: F) {
        self.inner.change_name(change)
    }
    pub fn change_data<F: Fn(&mut Data)>(&mut self, change: F) {
        self.inner.change_data(change)
    }
    // Public handle into this reactive's derived struct — the only way the
    // derived module (and user code) reaches the memos. Lives in the main
    // module because it touches `inner`.
    pub fn derived_business_derived(&self) -> &business_derived::Struct<Data::Address> {
        self.inner
            .derived_business_derived
            .get()
            .expect("derived memos initialized in Reactive::new")
    }
}

////// EVERYTHING BELOW WILL BE IN DERIVED MODULE

// #[reactive_derived(business_derived, business -> <Name: AsRef<str> + 'static, Data: BusinessData> -> <Data::Address>)]
// pub(crate) trait BusinessDerived<Addr: ToString + PartialEq + 'static> {
//     fn address(&self) -> Addr {
//         self.get_data().get_address()
//     }
// }
pub(crate) trait BusinessDerived<Address: ToString> {
    fn get_total_revenue_dollar(&self) -> rsconnect::ComputedRef<'_, f32>;
    fn get_total_cost_dollar(&self) -> rsconnect::ComputedRef<'_, f32>;
    fn get_profit_dollar(&self) -> rsconnect::ComputedRef<'_, f32>;
    fn get_address(&self) -> rsconnect::ComputedRef<'_, Address>;
}

pub(crate) mod business_derived {
    use super::*;

    pub struct Struct<Address: ToString + PartialEq + 'static> {
        signal_total_revenue_dollar: rsconnect::Computed<f32>,
        signal_total_cost_dollar: rsconnect::Computed<f32>,
        signal_profit_dollar: rsconnect::Computed<f32>,
        signal_address: rsconnect::Computed<Address>,
    }

    impl<Address: ToString + PartialEq + 'static> Struct<Address> {
        // Double link, derived -> reactive side: `Struct::new` receives a
        // clone of the parent `Reactive` (a cheap `Rc` handle copy — the
        // wrapper's `Clone` never touches the data). Each memo closure holds
        // its own clone and dispatches at evaluation time through the
        // `Calculation` trait on `business::Reactive`, using only that type's
        // public API — nothing from the main module's internals is named
        // here, so this file splits out cleanly. Bodies run verbatim.
        #[allow(private_bounds)]
        pub fn new<T: Clone + Calculation<Address> + 'static>(reactive: T) -> Self {
            let reactive_total_revenue_dollar = reactive.clone();
            let reactive_total_cost_dollar = reactive.clone();
            let reactive_profit_dollar = reactive.clone();
            let reactive_address = reactive.clone();
            Self {
                signal_total_revenue_dollar: rsconnect::memo(move || {
                    reactive_total_revenue_dollar.calculate_total_revenue_dollar()
                }),
                signal_total_cost_dollar: rsconnect::memo(move || {
                    reactive_total_cost_dollar.calculate_total_cost_dollar()
                }),
                signal_profit_dollar: rsconnect::memo(move || {
                    reactive_profit_dollar.calculate_profit_dollar()
                }),
                signal_address: rsconnect::memo(move || reactive_address.calculate_address()),
            }
        }
    }

    trait Calculation<Address: ToString + PartialEq> {
        fn calculate_total_revenue_dollar(&self) -> f32;
        fn calculate_total_cost_dollar(&self) -> f32;
        fn calculate_profit_dollar(&self) -> f32;
        fn calculate_address(&self) -> Address;
    }

    #[allow(non_camel_case_types)]
    trait ReturnedTypes<Address> {
        type calculate_total_revenue_dollar;
        type calculate_total_cost_dollar;
        type calculate_profit_dollar;
        type calculate_address;
    }

    impl<Address, Name: AsRef<str> + 'static, Data: BusinessData> ReturnedTypes<Address>
        for business::Reactive<Name, Data>
    {
        type calculate_total_revenue_dollar = f32;
        type calculate_total_cost_dollar = f32;
        type calculate_profit_dollar = f32;
        type calculate_address = Address;
    }

    impl<Name: AsRef<str> + 'static, Data: BusinessData> Calculation<Data::Address>
        for business::Reactive<Name, Data>
    {
        fn calculate_total_revenue_dollar(
            &self,
        ) -> <Self as ReturnedTypes<Data::Address>>::calculate_total_revenue_dollar {
            (*self.get_items_sold() as f32) * *self.get_item_price_dollar()
        }
        fn calculate_total_cost_dollar(
            &self,
        ) -> <Self as ReturnedTypes<Data::Address>>::calculate_total_cost_dollar {
            (*self.get_items_produced() as f32) * *self.get_item_cost_dollar()
        }
        fn calculate_profit_dollar(
            &self,
        ) -> <Self as ReturnedTypes<Data::Address>>::calculate_profit_dollar {
            *self.get_total_revenue_dollar() - *self.get_total_cost_dollar()
        }
        fn calculate_address(&self) -> <Self as ReturnedTypes<Data::Address>>::calculate_address {
            self.get_data().get_address()
        }
    }

    impl<Name: AsRef<str> + 'static, Data: BusinessData> BusinessDerived<Data::Address>
        for business::Reactive<Name, Data>
    {
        fn get_total_revenue_dollar(&self) -> rsconnect::ComputedRef<'_, f32> {
            self.derived_business_derived()
                .signal_total_revenue_dollar
                .read()
        }
        fn get_total_cost_dollar(&self) -> rsconnect::ComputedRef<'_, f32> {
            self.derived_business_derived()
                .signal_total_cost_dollar
                .read()
        }
        fn get_profit_dollar(&self) -> rsconnect::ComputedRef<'_, f32> {
            self.derived_business_derived().signal_profit_dollar.read()
        }
        fn get_address(&self) -> rsconnect::ComputedRef<'_, Data::Address> {
            self.derived_business_derived().signal_address.read()
        }
    }
}

////// TESTS:

struct TestAddressData;
impl BusinessData for TestAddressData {
    type Address = String;
    fn get_address(&self) -> Self::Address {
        "Testville".to_string()
    }
}

#[test]
fn door2_memos_work_through_rc() {
    let mut b = business::Reactive::new(Business {
        item_price_dollar: 20.0,
        items_sold: 6,
        item_cost_dollar: 10.0,
        items_produced: 10,
        name: "biz".to_string(),
        data: TestAddressData,
    });
    assert_eq!(*b.get_total_revenue_dollar(), 120.0);
    assert_eq!(*b.get_total_cost_dollar(), 100.0);
    assert_eq!(*b.get_profit_dollar(), 20.0);
    assert_eq!(*b.get_address(), "Testville");
    assert_eq!(*b.get_total_revenue_dollar(), 120.0); // memoized path still correct

    b.change_item_price_dollar(|p| *p = 30.0);
    assert_eq!(*b.get_total_revenue_dollar(), 180.0);
    assert_eq!(*b.get_profit_dollar(), 80.0);

    // Stable identity across moves: the memos capture `Rc` clones, so the
    // computations survive boxing and moving (no self-pointer rebuild).
    let boxed = Box::new(b);
    let mut moved = *boxed;
    moved.change_items_sold(|s| *s = 10);
    assert_eq!(*moved.get_total_revenue_dollar(), 300.0);
    assert_eq!(*moved.get_profit_dollar(), 200.0);
}
