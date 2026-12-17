#[cfg(test)]
mod reactive_derived_macro_tests {
    use super::*;

    #[test]
    fn reactive_derived_business_example() {
        let attr = ReactiveDerivedAttr {
            derived_module_name: parse_quote!(business_derived),
            reactive_paths: vec![(
                parse_quote!(business),
                Some(parse_quote!(<Name: AsRef<str> + 'static, Data: BusinessData>)),
                Some(parse_quote!(<Data::Address>)),
            )],
        };

        let business_trait: ItemTrait = parse_quote! {
            pub(crate) trait BusinessDerived<Address: ToString + PartialEq> {
                fn total_revenue_dollar(&self) -> f32 {
                    (*self.get_items_sold() as f32) * *self.get_item_price_dollar()
                }
                fn total_cost_dollar(&self) -> f32 {
                    (*self.get_items_produced() as f32) * *self.get_item_cost_dollar()
                }
                fn profit_dollar(&self) -> f32 {
                    *self.get_total_revenue_dollar() - *self.get_total_cost_dollar()
                }
                fn address(&self) -> Data::Address {
                    self.get_data().get_address()
                }
            }
        };

        let result = reactive_derived(attr, business_trait).unwrap().to_string();

        let expected = quote! {
            pub(crate) trait BusinessDerived<Address: ToString + PartialEq> {
                fn get_total_revenue_dollar(&self) -> rsconnect::ComputedRef<'_, f32>;
                fn get_total_cost_dollar(&self) -> rsconnect::ComputedRef<'_, f32>;
                fn get_profit_dollar(&self) -> rsconnect::ComputedRef<'_, f32>;
                fn get_address(&self) -> rsconnect::ComputedRef<'_, Address>;
            }
            pub(crate) mod business_derived {
                use super::*;
                pub struct Struct<Address: ToString + PartialEq> {
                    signal_total_revenue_dollar: rsconnect::Computed<f32>,
                    signal_total_cost_dollar: rsconnect::Computed<f32>,
                    signal_profit_dollar: rsconnect::Computed<f32>,
                    signal_address: rsconnect::Computed<Address>,
                }
                impl<Address: ToString + PartialEq + 'static> Struct<Address> {
                    pub fn new<Name: AsRef<str> + 'static, Data: BusinessData<Address = Address>>(
                        reactive: business::Reactive<Name, Data>,
                    ) -> Self {
                        let reactive_total_revenue_dollar = reactive.clone();
                        let reactive_total_cost_dollar = reactive.clone();
                        let reactive_profit_dollar = reactive.clone();
                        let reactive_address = reactive.clone();
                        Self {
                            signal_total_revenue_dollar: rsconnect::memo(move || reactive_total_revenue_dollar.calculate_total_revenue_dollar()),
                            signal_total_cost_dollar: rsconnect::memo(move || reactive_total_cost_dollar.calculate_total_cost_dollar()),
                            signal_profit_dollar: rsconnect::memo(move || reactive_profit_dollar.calculate_profit_dollar()),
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
                impl<Name: AsRef<str> + 'static, Data: BusinessData> Calculation<Data::Address>
                    for business::Reactive<Name, Data>
                {
                    fn calculate_total_revenue_dollar(&self) -> f32 {
                        (*self.get_items_sold() as f32) * *self.get_item_price_dollar()
                    }
                    fn calculate_total_cost_dollar(&self) -> f32 {
                        (*self.get_items_produced() as f32) * *self.get_item_cost_dollar()
                    }
                    fn calculate_profit_dollar(&self) -> f32 {
                        *self.get_total_revenue_dollar() - *self.get_total_cost_dollar()
                    }
                    fn calculate_address(&self) -> Data::Address {
                        self.get_data().get_address()
                    }
                }
                impl<Name: AsRef<str> + 'static, Data: BusinessData> BusinessDerived<Data::Address>
                    for business::Reactive<Name, Data>
                {
                    fn get_total_revenue_dollar(&self) -> rsconnect::ComputedRef<'_, f32> {
                        self.derived_business_derived().signal_total_revenue_dollar.read()
                    }
                    fn get_total_cost_dollar(&self) -> rsconnect::ComputedRef<'_, f32> {
                        self.derived_business_derived().signal_total_cost_dollar.read()
                    }
                    fn get_profit_dollar(&self) -> rsconnect::ComputedRef<'_, f32> {
                        self.derived_business_derived().signal_profit_dollar.read()
                    }
                    fn get_address(&self) -> rsconnect::ComputedRef<'_, Data::Address> {
                        self.derived_business_derived().signal_address.read()
                    }
                }
            }
        }
        .to_string();

        assert_eq!(result, expected);
    }
}
