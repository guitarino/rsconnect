use crate::attr_reactive_derived::ReactiveDerivedAttr;
use proc_macro2::{Span, TokenStream};
use syn::{Error, ItemTrait, Result};

pub(crate) fn reactive_derived(
    _attr: ReactiveDerivedAttr,
    _item: ItemTrait,
) -> Result<TokenStream> {
    Err(Error::new(
        Span::call_site(),
        "reactive_derived generator not implemented",
    ))
}

#[cfg(test)]
mod reactive_derived_macro_tests {
    use super::*;
    use pretty_assertions::assert_eq;
    use quote::quote;
    use syn::parse_quote;

    // Compare canonical AST renderings, not raw token-stream strings:
    // proc-macro2's Display tightens adjacent punctuation only when lexed
    // adjacently, so a source-lexed `>>` and an AST-re-emitted `> >` render
    // differently for identical streams (even inside Group tokens). Parsing
    // both sides into syn items removes that artifact and validates the
    // output parses as Rust.
    fn canonical_items(source: &str) -> Vec<String> {
        use quote::ToTokens;
        syn::parse_file(source)
            .expect("output is not valid Rust")
            .items
            .into_iter()
            .map(|item| item.to_token_stream().to_string())
            .collect()
    }

    #[test]
    #[ignore]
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
                fn address(&self) -> Address {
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
                    fn calculate_address(
                        &self,
                    ) -> <Self as ReturnedTypes<Data::Address>>::calculate_address {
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

        assert_eq!(canonical_items(&result), canonical_items(&expected));
    }
}
