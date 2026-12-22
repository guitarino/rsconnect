pub trait BusinessData: 'static {
    type Address: ToString + PartialEq + 'static;

    fn get_address(&self) -> Self::Address;
}

mod business_file {
    use super::{BusinessData, business_derived_file, business_metadata_file};

    // #[reactive(business, business_derived -> <Data::Address>)]
    // pub struct Business<Name: AsRef<str> + 'static, Data: BusinessData> {
    //     pub item_price_dollar: f32,
    //     pub items_sold: u32,
    //     pub item_cost_dollar: f32,
    //     pub items_produced: u32,
    //     pub name: Name,
    //     pub data: Data,
    //     pub metadata: business_metadata_file::business_metadata::Reactive,
    // }
    pub struct Business<Name: AsRef<str> + 'static, Data: BusinessData> {
        pub item_price_dollar: f32,
        pub items_sold: u32,
        pub item_cost_dollar: f32,
        pub items_produced: u32,
        pub name: Name,
        pub data: Data,
        pub metadata: business_metadata_file::business_metadata::Reactive,
    }

    pub mod business {
        use super::*;
        pub(super) struct ReactiveData<Name: AsRef<str> + 'static, Data: BusinessData> {
            scope: rsconnect::Scope,
            signal_item_price_dollar: rsconnect::Signal<f32>,
            signal_items_sold: rsconnect::Signal<u32>,
            signal_item_cost_dollar: rsconnect::Signal<f32>,
            signal_items_produced: rsconnect::Signal<u32>,
            signal_name: rsconnect::Signal<Name>,
            signal_data: rsconnect::Signal<Data>,
            signal_metadata: rsconnect::Signal<business_metadata_file::business_metadata::Reactive>,
            pub(super) derived_business_derived:
                std::cell::OnceCell<business_derived_file::business_derived::Struct<Data::Address>>,
        }
        impl<Name: AsRef<str> + 'static, Data: BusinessData> ReactiveData<Name, Data> {
            pub(super) fn new(init: Business<Name, Data>) -> Self {
                let (
                    (
                        signal_item_price_dollar,
                        signal_items_sold,
                        signal_item_cost_dollar,
                        signal_items_produced,
                        signal_name,
                        signal_data,
                        signal_metadata,
                        derived_business_derived,
                    ),
                    scope,
                ) = rsconnect::scope_with(move || {
                    (
                        rsconnect::signal(init.item_price_dollar),
                        rsconnect::signal(init.items_sold),
                        rsconnect::signal(init.item_cost_dollar),
                        rsconnect::signal(init.items_produced),
                        rsconnect::signal(init.name),
                        rsconnect::signal(init.data),
                        rsconnect::signal(init.metadata),
                        std::cell::OnceCell::new(),
                    )
                });
                Self {
                    scope,
                    signal_item_price_dollar,
                    signal_items_sold,
                    signal_item_cost_dollar,
                    signal_items_produced,
                    signal_name,
                    signal_data,
                    signal_metadata,
                    derived_business_derived,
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
            pub(super) fn get_metadata(
                &self,
            ) -> rsconnect::SignalReadGuard<'_, business_metadata_file::business_metadata::Reactive>
            {
                self.signal_metadata.read()
            }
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
            pub(super) fn change_metadata<
                F: Fn(&mut business_metadata_file::business_metadata::Reactive),
            >(
                &self,
                change: F,
            ) {
                self.signal_metadata.update(change)
            }
            pub(super) fn get_mut_metadata(
                &self,
            ) -> rsconnect::ReactiveBorrowGuard<business_metadata_file::business_metadata::Reactive>
            {
                rsconnect::ReactiveBorrowGuard::new(&self.signal_metadata)
            }
        }
        impl<Name: AsRef<str> + 'static, Data: BusinessData> Drop for ReactiveData<Name, Data> {
            fn drop(&mut self) {
                self.scope.dispose();
            }
        }
        pub struct Reactive<Name: AsRef<str> + 'static, Data: BusinessData> {
            pub(super) inner: std::rc::Rc<ReactiveData<Name, Data>>,
        }

        pub struct ReactiveWeak<Name: AsRef<str> + 'static, Data: BusinessData> {
            inner: std::rc::Weak<ReactiveData<Name, Data>>,
        }

        impl<Name: AsRef<str> + 'static, Data: BusinessData> Reactive<Name, Data> {
            pub fn downgrade(&self) -> ReactiveWeak<Name, Data> {
                ReactiveWeak {
                    inner: std::rc::Rc::downgrade(&self.inner),
                }
            }
        }

        impl<Name: AsRef<str> + 'static, Data: BusinessData> ReactiveWeak<Name, Data> {
            pub fn upgrade(&self) -> Option<Reactive<Name, Data>> {
                self.inner.upgrade().map(|inner| Reactive { inner })
            }
        }
        impl<Name: AsRef<str> + 'static, Data: BusinessData> Clone for Reactive<Name, Data> {
            fn clone(&self) -> Self {
                Self {
                    inner: std::rc::Rc::clone(&self.inner),
                }
            }
        }
        impl<Name: AsRef<str> + 'static, Data: BusinessData> rsconnect::ReactiveSource
            for Reactive<Name, Data>
        {
            type Weak = ReactiveWeak<Name, Data>;
            fn downgrade(&self) -> Self::Weak {
                Reactive::downgrade(self)
            }
            fn from_weak(weak: &Self::Weak) -> Option<Self> {
                ReactiveWeak::upgrade(weak)
            }
        }

        #[allow(clippy::from_over_into, clippy::clone_on_copy)]
        impl<Name: AsRef<str> + 'static, Data: BusinessData> Into<Business<Name, Data>>
            for &Reactive<Name, Data>
        where
            for<'__> <f32 as rsconnect::TypeIdentity<'__>>::This: Clone,
            for<'__> <u32 as rsconnect::TypeIdentity<'__>>::This: Clone,
            for<'__> <f32 as rsconnect::TypeIdentity<'__>>::This: Clone,
            for<'__> <u32 as rsconnect::TypeIdentity<'__>>::This: Clone,
            for<'__> <Name as rsconnect::TypeIdentity<'__>>::This: Clone,
            for<'__> <Data as rsconnect::TypeIdentity<'__>>::This: Clone,
            for<'__> <business_metadata_file::business_metadata::Reactive as rsconnect::TypeIdentity<'__>>::This:
                Clone,
        {
            fn into(self) -> Business<Name, Data> {
                Business {
                    item_price_dollar: self.get_item_price_dollar().clone(),
                    items_sold: self.get_items_sold().clone(),
                    item_cost_dollar: self.get_item_cost_dollar().clone(),
                    items_produced: self.get_items_produced().clone(),
                    name: self.get_name().clone(),
                    data: self.get_data().clone(),
                    metadata: self.get_metadata().clone(),
                }
            }
        }

        #[allow(clippy::clone_on_copy)]
        impl<Name: AsRef<str> + 'static, Data: BusinessData>
            rsconnect::InertSync<Business<Name, Data>> for Reactive<Name, Data>
        where
            for<'__> <f32 as rsconnect::TypeIdentity<'__>>::This: Clone,
            for<'__> <u32 as rsconnect::TypeIdentity<'__>>::This: Clone,
            for<'__> <f32 as rsconnect::TypeIdentity<'__>>::This: Clone,
            for<'__> <u32 as rsconnect::TypeIdentity<'__>>::This: Clone,
            for<'__> <Name as rsconnect::TypeIdentity<'__>>::This: Clone,
            for<'__> <Data as rsconnect::TypeIdentity<'__>>::This: Clone,
            for<'__> <business_metadata_file::business_metadata::Reactive as rsconnect::TypeIdentity<'__>>::This:
                Clone,
        {
            fn sync_from(&mut self, inert_object: &Business<Name, Data>) {
                rsconnect::run_action(|| {
                    self.change_item_price_dollar(|value| {
                        *value = inert_object.item_price_dollar.clone()
                    });
                    self.change_items_sold(|value| *value = inert_object.items_sold.clone());
                    self.change_item_cost_dollar(|value| {
                        *value = inert_object.item_cost_dollar.clone()
                    });
                    self.change_items_produced(|value| *value = inert_object.items_produced.clone());
                    self.change_name(|value| *value = inert_object.name.clone());
                    self.change_data(|value| *value = inert_object.data.clone());
                    self.change_metadata(|value| *value = inert_object.metadata.clone());
                });
            }
            fn sync_to(&self, inert_object: &mut Business<Name, Data>) {
                inert_object.item_price_dollar = self.get_item_price_dollar().clone();
                inert_object.items_sold = self.get_items_sold().clone();
                inert_object.item_cost_dollar = self.get_item_cost_dollar().clone();
                inert_object.items_produced = self.get_items_produced().clone();
                inert_object.name = self.get_name().clone();
                inert_object.data = self.get_data().clone();
                inert_object.metadata = self.get_metadata().clone();
            }
        }

        impl<Name: AsRef<str> + 'static, Data: BusinessData> rsconnect::Observe for Reactive<Name, Data> {
            fn observe_all(&self) {
                self.get_item_price_dollar();
                self.get_items_sold();
                self.get_item_cost_dollar();
                self.get_items_produced();
                self.get_name();
                self.get_data();
                self.get_metadata();
            }
        }
    }

    impl<Name: AsRef<str> + 'static, Data: BusinessData> business::Reactive<Name, Data> {
        pub fn new(init: Business<Name, Data>) -> Self {
            let reactive = Self {
                inner: std::rc::Rc::new(business::ReactiveData::new(init)),
            };
            let derived_business_derived =
                business_derived_file::business_derived::Struct::new(reactive.clone());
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
        pub fn get_metadata(
            &self,
        ) -> rsconnect::SignalReadGuard<'_, business_metadata_file::business_metadata::Reactive>
        {
            self.inner.get_metadata()
        }
        pub fn change_item_price_dollar<F: Fn(&mut f32)>(&mut self, change: F) -> &mut Self {
            self.inner.change_item_price_dollar(change);
            self
        }
        pub fn change_items_sold<F: Fn(&mut u32)>(&mut self, change: F) -> &mut Self {
            self.inner.change_items_sold(change);
            self
        }
        pub fn change_item_cost_dollar<F: Fn(&mut f32)>(&mut self, change: F) -> &mut Self {
            self.inner.change_item_cost_dollar(change);
            self
        }
        pub fn change_items_produced<F: Fn(&mut u32)>(&mut self, change: F) -> &mut Self {
            self.inner.change_items_produced(change);
            self
        }
        pub fn change_name<F: Fn(&mut Name)>(&mut self, change: F) -> &mut Self {
            self.inner.change_name(change);
            self
        }
        pub fn change_data<F: Fn(&mut Data)>(&mut self, change: F) -> &mut Self {
            self.inner.change_data(change);
            self
        }
        pub fn change_metadata<F: Fn(&mut business_metadata_file::business_metadata::Reactive)>(
            &mut self,
            change: F,
        ) -> &mut Self {
            self.inner.change_metadata(change);
            self
        }
        pub fn get_mut_metadata(
            &self,
        ) -> rsconnect::ReactiveBorrowGuard<business_metadata_file::business_metadata::Reactive>
        {
            self.inner.get_mut_metadata()
        }
        pub fn derived_business_derived(
            &self,
        ) -> &business_derived_file::business_derived::Struct<Data::Address> {
            self.inner
                .derived_business_derived
                .get()
                .expect("derived memos initialized in Reactive::new")
        }
    }
}

mod business_metadata_file {
    // #[reactive(business_metadata)]
    // pub struct BusinessMetadata {
    //     pub worker_count: u32,
    // }
    pub struct BusinessMetadata {
        pub worker_count: u32,
    }

    pub mod business_metadata {
        use super::*;
        pub(super) struct ReactiveData {
            scope: rsconnect::Scope,
            signal_worker_count: rsconnect::Signal<u32>,
        }
        impl ReactiveData {
            pub(super) fn new(init: BusinessMetadata) -> Self {
                let (signal_worker_count, scope) =
                    rsconnect::scope_with(move || rsconnect::signal(init.worker_count));
                Self {
                    scope,
                    signal_worker_count,
                }
            }
            pub(super) fn get_worker_count(&self) -> rsconnect::SignalReadGuard<'_, u32> {
                self.signal_worker_count.read()
            }
            pub(super) fn change_worker_count<F: Fn(&mut u32)>(&self, change: F) {
                self.signal_worker_count.update(change)
            }
            pub(super) fn get_mut_worker_count(&self) -> rsconnect::ReactiveBorrowGuard<u32> {
                rsconnect::ReactiveBorrowGuard::new(&self.signal_worker_count)
            }
        }
        impl Drop for ReactiveData {
            fn drop(&mut self) {
                self.scope.dispose();
            }
        }
        pub struct Reactive {
            pub(super) inner: std::rc::Rc<ReactiveData>,
        }

        pub struct ReactiveWeak {
            inner: std::rc::Weak<ReactiveData>,
        }

        impl Reactive {
            pub fn downgrade(&self) -> ReactiveWeak {
                ReactiveWeak {
                    inner: std::rc::Rc::downgrade(&self.inner),
                }
            }
        }

        impl ReactiveWeak {
            pub fn upgrade(&self) -> Option<Reactive> {
                self.inner.upgrade().map(|inner| Reactive { inner })
            }
        }
        impl Clone for Reactive {
            fn clone(&self) -> Self {
                Self {
                    inner: std::rc::Rc::clone(&self.inner),
                }
            }
        }
        impl rsconnect::ReactiveSource for Reactive {
            type Weak = ReactiveWeak;
            fn downgrade(&self) -> Self::Weak {
                Reactive::downgrade(self)
            }
            fn from_weak(weak: &Self::Weak) -> Option<Self> {
                ReactiveWeak::upgrade(weak)
            }
        }
        impl rsconnect::AsBorrow for Reactive {
            type Borrow = ReactiveBorrow;
            fn as_borrow(inner: rsconnect::Signal<Self>) -> Self::Borrow {
                ReactiveBorrow { inner }
            }
        }
        pub struct ReactiveBorrow {
            inner: rsconnect::Signal<Reactive>,
        }
        impl rsconnect::ReactiveUnsafeInner<rsconnect::Signal<Reactive>> for ReactiveBorrow {
            unsafe fn get_inner(&mut self) -> &mut rsconnect::Signal<Reactive> {
                &mut self.inner
            }
        }
    }

    impl business_metadata::Reactive {
        pub fn new(init: BusinessMetadata) -> Self {
            Self {
                inner: std::rc::Rc::new(business_metadata::ReactiveData::new(init)),
            }
        }
        pub fn get_worker_count(&self) -> rsconnect::SignalReadGuard<'_, u32> {
            self.inner.get_worker_count()
        }
        pub fn change_worker_count<F: Fn(&mut u32)>(&mut self, change: F) -> &mut Self {
            self.inner.change_worker_count(change);
            self
        }
        #[allow(dead_code)]
        pub fn get_mut_worker_count(&self) -> rsconnect::ReactiveBorrowGuard<u32> {
            self.inner.get_mut_worker_count()
        }
    }

    #[allow(dead_code)]
    impl business_metadata::ReactiveBorrow {
        pub fn change_worker_count<F: Fn(&mut u32)>(&mut self, change: F) -> &mut Self {
            rsconnect::change_reactive_inner_field!(self, change_worker_count, change);
            self
        }
    }
}

mod business_derived_file {
    use super::{BusinessData, business_file};

    // #[reactive_derived(
    //     business_derived,
    //     business_file::business -> <Name: AsRef<str> + 'static, Data: BusinessData> -> <Data::Address>
    // )]
    // pub(crate) trait BusinessDerived<Address: ToString + PartialEq + 'static> {
    //     fn total_revenue_dollar(&self) -> f32 {
    //         (*self.get_items_sold() as f32) * *self.get_item_price_dollar()
    //     }
    //     fn total_cost_dollar(&self) -> f32 {
    //         (*self.get_items_produced() as f32) * *self.get_item_cost_dollar()
    //     }
    //     fn profit_dollar(&self) -> f32 {
    //         *self.get_total_revenue_dollar() - *self.get_total_cost_dollar()
    //     }
    //     fn address(&self) -> Address {
    //         self.get_data().get_address()
    //     }
    // }
    pub trait BusinessDerived<Address: ToString> {
        fn get_total_revenue_dollar(&self) -> rsconnect::ComputedRef<'_, f32>;
        fn get_total_cost_dollar(&self) -> rsconnect::ComputedRef<'_, f32>;
        fn get_profit_dollar(&self) -> rsconnect::ComputedRef<'_, f32>;
        fn get_address(&self) -> rsconnect::ComputedRef<'_, Address>;
    }

    pub mod business_derived {
        use super::*;

        pub struct Struct<Address: ToString + PartialEq + 'static> {
            scope: rsconnect::Scope,
            signal_total_revenue_dollar: rsconnect::Computed<f32>,
            signal_total_cost_dollar: rsconnect::Computed<f32>,
            signal_profit_dollar: rsconnect::Computed<f32>,
            signal_address: rsconnect::Computed<Address>,
        }

        impl<Address: ToString + PartialEq + 'static> Struct<Address> {
            #[allow(private_bounds)]
            pub fn new<Reactive: Calculation<Address> + rsconnect::ReactiveSource + 'static>(
                reactive: Reactive,
            ) -> Self {
                let reactive_total_revenue_dollar = reactive.downgrade();
                let reactive_total_cost_dollar = reactive.downgrade();
                let reactive_profit_dollar = reactive.downgrade();
                let reactive_address = reactive.downgrade();
                let (
                    (
                        signal_total_revenue_dollar,
                        signal_total_cost_dollar,
                        signal_profit_dollar,
                        signal_address,
                    ),
                    scope,
                ) = rsconnect::scope_with(move || {
                    (
                        rsconnect::memo(move || {
                            <Reactive as rsconnect::ReactiveSource>::from_weak(
                                &reactive_total_revenue_dollar,
                            )
                            .expect("reactive object outlives its derived memos")
                            .calculate_total_revenue_dollar()
                        }),
                        rsconnect::memo(move || {
                            <Reactive as rsconnect::ReactiveSource>::from_weak(
                                &reactive_total_cost_dollar,
                            )
                            .expect("reactive object outlives its derived memos")
                            .calculate_total_cost_dollar()
                        }),
                        rsconnect::memo(move || {
                            <Reactive as rsconnect::ReactiveSource>::from_weak(
                                &reactive_profit_dollar,
                            )
                            .expect("reactive object outlives its derived memos")
                            .calculate_profit_dollar()
                        }),
                        rsconnect::memo(move || {
                            <Reactive as rsconnect::ReactiveSource>::from_weak(&reactive_address)
                                .expect("reactive object outlives its derived memos")
                                .calculate_address()
                        }),
                    )
                });
                Self {
                    scope,
                    signal_total_revenue_dollar,
                    signal_total_cost_dollar,
                    signal_profit_dollar,
                    signal_address,
                }
            }
        }

        impl<Address: ToString + PartialEq + 'static> Drop for Struct<Address> {
            fn drop(&mut self) {
                self.scope.dispose();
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
            for business_file::business::Reactive<Name, Data>
        {
            type calculate_total_revenue_dollar = f32;
            type calculate_total_cost_dollar = f32;
            type calculate_profit_dollar = f32;
            type calculate_address = Address;
        }

        impl<Name: AsRef<str> + 'static, Data: BusinessData> Calculation<Data::Address>
            for business_file::business::Reactive<Name, Data>
        {
            fn calculate_total_revenue_dollar(
                &self,
            ) -> <Self as ReturnedTypes<Data::Address>>::calculate_total_revenue_dollar
            {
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
            fn calculate_address(
                &self,
            ) -> <Self as ReturnedTypes<Data::Address>>::calculate_address {
                self.get_data().get_address()
            }
        }

        impl<Name: AsRef<str> + 'static, Data: BusinessData> BusinessDerived<Data::Address>
            for business_file::business::Reactive<Name, Data>
        {
            #[allow(private_interfaces)]
            fn get_total_revenue_dollar(
                &self,
            ) -> rsconnect::ComputedRef<
                '_,
                <Self as ReturnedTypes<Data::Address>>::calculate_total_revenue_dollar,
            > {
                self.derived_business_derived()
                    .signal_total_revenue_dollar
                    .read()
            }

            #[allow(private_interfaces)]
            fn get_total_cost_dollar(
                &self,
            ) -> rsconnect::ComputedRef<
                '_,
                <Self as ReturnedTypes<Data::Address>>::calculate_total_cost_dollar,
            > {
                self.derived_business_derived()
                    .signal_total_cost_dollar
                    .read()
            }

            #[allow(private_interfaces)]
            fn get_profit_dollar(
                &self,
            ) -> rsconnect::ComputedRef<
                '_,
                <Self as ReturnedTypes<Data::Address>>::calculate_profit_dollar,
            > {
                self.derived_business_derived().signal_profit_dollar.read()
            }

            #[allow(private_interfaces)]
            fn get_address(
                &self,
            ) -> rsconnect::ComputedRef<'_, <Self as ReturnedTypes<Data::Address>>::calculate_address>
            {
                self.derived_business_derived().signal_address.read()
            }
        }
    }
}

mod test {
    use super::BusinessData;
    use super::business_derived_file::*;
    use super::business_file::*;
    use super::business_metadata_file::*;

    #[derive(Clone)]
    struct AddressData {
        unit: i32,
        street: &'static str,
    }

    impl BusinessData for AddressData {
        type Address = String;

        fn get_address(&self) -> Self::Address {
            format!("{} {}", self.unit, self.street)
        }
    }

    #[test]
    fn manual_business_works() {
        let baseline = rsconnect::count();
        let mut b = business::Reactive::new(Business {
            item_cost_dollar: 10.0,
            item_price_dollar: 20.0,
            items_produced: 10,
            items_sold: 6,
            name: "Squid Games".to_string(),
            data: AddressData {
                unit: 100,
                street: "main st",
            },
            metadata: business_metadata::Reactive::new(BusinessMetadata { worker_count: 7 }),
        });

        assert_eq!(*b.get_profit_dollar(), 20.0);
        assert_eq!(*b.get_total_cost_dollar(), 100.0);
        assert_eq!(*b.get_total_revenue_dollar(), 120.0);
        assert_eq!(*b.get_name(), "Squid Games");
        assert_eq!(b.get_data().get_address().to_string(), "100 main st");

        b.change_item_price_dollar(|val| *val = 30.0);

        assert_eq!(*b.get_total_cost_dollar(), 100.0);
        assert_eq!(*b.get_total_revenue_dollar(), 180.0);
        assert_eq!(*b.get_profit_dollar(), 80.0);

        b.change_item_cost_dollar(|val| *val = 15.0);

        assert_eq!(*b.get_total_revenue_dollar(), 180.0);
        assert_eq!(*b.get_total_cost_dollar(), 150.0);
        assert_eq!(*b.get_profit_dollar(), 30.0);

        let mut b = Box::new(b);

        assert_eq!(*b.get_profit_dollar(), 30.0);
        assert_eq!(*b.get_total_cost_dollar(), 150.0);
        assert_eq!(*b.get_total_revenue_dollar(), 180.0);

        b.change_items_sold(|val| *val = 7);

        assert_eq!(*b.get_total_cost_dollar(), 150.0);
        assert_eq!(*b.get_total_revenue_dollar(), 210.0);
        assert_eq!(*b.get_profit_dollar(), 60.0);

        b.change_items_produced(|val| *val = 11);

        assert_eq!(*b.get_total_revenue_dollar(), 210.0);
        assert_eq!(*b.get_total_cost_dollar(), 165.0);
        assert_eq!(*b.get_profit_dollar(), 45.0);

        b.change_name(|name| *name = "Hunger Games".to_string());

        assert_eq!(*b.get_name(), "Hunger Games");

        b.change_data(|data| data.unit = 200);

        assert_eq!(*b.get_address(), "200 main st");

        // b (and its derived Struct) drop at the end of this scope; the
        // Drop impls dispose both scopes, so the graph returns to baseline.
        drop(b);
        assert_eq!(rsconnect::count(), baseline);
    }

    #[test]
    fn manual_business_metadata_guard_works() {
        let baseline = rsconnect::count();
        let mut b = business::Reactive::new(Business {
            item_cost_dollar: 10.0,
            item_price_dollar: 20.0,
            items_produced: 10,
            items_sold: 6,
            name: "Squid Games".to_string(),
            data: AddressData {
                unit: 100,
                street: "main st",
            },
            metadata: business_metadata::Reactive::new(BusinessMetadata { worker_count: 7 }),
        });

        assert_eq!(*b.get_metadata().get_worker_count(), 7);

        b.get_mut_metadata()
            .into_borrow()
            .change_worker_count(|val| *val = 42);

        assert_eq!(*b.get_metadata().get_worker_count(), 42);

        assert_eq!(*b.get_profit_dollar(), 20.0);

        b.change_metadata(|metadata| {
            metadata.change_worker_count(|val| *val = 99);
        });
        assert_eq!(*b.get_metadata().get_worker_count(), 99);

        drop(b);
        assert_eq!(rsconnect::count(), baseline);
    }

    #[test]
    fn cloning_into_inert() {
        let mut b = business::Reactive::new(Business {
            item_cost_dollar: 10.0,
            item_price_dollar: 20.0,
            items_produced: 10,
            items_sold: 6,
            name: "Squid Games".to_string(),
            data: AddressData {
                unit: 100,
                street: "main st",
            },
            metadata: business_metadata::Reactive::new(BusinessMetadata { worker_count: 7 }),
        });

        b.change_item_cost_dollar(|val| {
            *val = 11.0;
        });

        let b_inert: Business<String, AddressData> = (&b).into();

        assert_eq!(b_inert.item_cost_dollar, 11.0)
    }

    #[test]
    fn manual_inert_sync_works() {
        let mut b = business::Reactive::new(Business {
            item_cost_dollar: 10.0,
            item_price_dollar: 20.0,
            items_produced: 10,
            items_sold: 6,
            name: "Squid Games".to_string(),
            data: AddressData {
                unit: 100,
                street: "main st",
            },
            metadata: business_metadata::Reactive::new(BusinessMetadata { worker_count: 7 }),
        });

        let mut inert: Business<String, AddressData> = (&b).into();
        inert.item_price_dollar = 30.0;

        rsconnect::InertSync::sync_from(&mut b, &inert);
        assert_eq!(*b.get_item_price_dollar(), 30.0);
        assert_eq!(*b.get_total_revenue_dollar(), 180.0);

        b.change_items_sold(|val| *val = 9);
        rsconnect::InertSync::sync_to(&b, &mut inert);
        assert_eq!(inert.items_sold, 9);
        assert_eq!(inert.name, "Squid Games");
    }

    #[test]
    fn manual_observe_all_works() {
        let mut b = business::Reactive::new(Business {
            item_cost_dollar: 10.0,
            item_price_dollar: 20.0,
            items_produced: 10,
            items_sold: 6,
            name: "Squid Games".to_string(),
            data: AddressData {
                unit: 100,
                street: "main st",
            },
            metadata: business_metadata::Reactive::new(BusinessMetadata { worker_count: 7 }),
        });

        let runs = std::rc::Rc::new(std::cell::Cell::new(0));
        let handle = rsconnect::effect({
            let b = b.clone();
            let runs = runs.clone();
            move || {
                rsconnect::Observe::observe_all(&b);
                runs.set(runs.get() + 1);
            }
        });
        assert_eq!(runs.get(), 1);

        b.change_item_price_dollar(|val| *val = 30.0);
        assert_eq!(runs.get(), 2);

        b.change_items_sold(|val| *val = 9);
        assert_eq!(runs.get(), 3);

        handle.dispose();
        drop(b);
    }
}
