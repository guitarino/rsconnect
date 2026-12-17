use crate::attr_reactive_derived::ReactiveDerivedAttr;
use proc_macro2::TokenStream;
use quote::{format_ident, quote};
use syn::{
    Error, Field, FnArg, GenericParam, Ident, ItemTrait, Result, ReturnType, TraitItem,
    TraitItemFn, TraitItemType, Type, parse_quote, spanned::Spanned,
};

struct ReactiveDerivedTraitFn {
    signal_ident: Ident,
    get_method_ident: Ident,
    calculate_method_ident: Ident,
    return_type: Type,
}

impl ReactiveDerivedTraitFn {
    fn new(item: &TraitItem) -> Result<Self> {
        let trait_fn = match item {
            TraitItem::Fn(trait_fn) => trait_fn,
            other => {
                return Err(Error::new(
                    other.span(),
                    "Unexpected trait item: only functions allowed",
                ));
            }
        };

        let return_type = match &trait_fn.sig.output {
            ReturnType::Type(_, ty) => (**ty).clone(),
            _ => {
                return Err(Error::new(
                    trait_fn.sig.output.span(),
                    "Trait functions must return the exact type",
                ));
            }
        };

        if matches!(return_type, Type::ImplTrait(_)) {
            return Err(Error::new(
                return_type.span(),
                "Trait functions must return the exact type",
            ));
        }

        // Door-2 rule: derived outputs become memos, which need owned values
        // (T: 'static + PartialEq). The old crate supported reference returns
        // via ReturnedTypes + lifetimes; that machinery is retired for them.
        if matches!(return_type, Type::Reference(_)) {
            return Err(Error::new(
                return_type.span(),
                "Derived methods must return owned values: they become memos, which need T: 'static + PartialEq",
            ));
        }

        if trait_fn.sig.inputs.len() != 1 {
            return Err(Error::new(
                trait_fn.sig.span(),
                "Trait functions must have exactly 1 input",
            ));
        }

        let first_arg = &trait_fn.sig.inputs[0];
        let valid_receiver = match first_arg {
            FnArg::Receiver(receiver) => {
                receiver.mutability.is_none()
                    && receiver.reference.is_some()
                    && receiver.colon_token.is_none()
            }
            _ => false,
        };
        if !valid_receiver {
            return Err(Error::new(
                first_arg.span(),
                "The first and only argument of the method should be &self",
            ));
        }

        if trait_fn.default.is_none() {
            return Err(Error::new(
                trait_fn.sig.span(),
                "Trait functions must have a definition",
            ));
        }

        let field_ident = &trait_fn.sig.ident;
        Ok(Self {
            signal_ident: format_ident!("signal_{}", field_ident),
            get_method_ident: format_ident!("get_{}", field_ident),
            calculate_method_ident: format_ident!("calculate_{}", field_ident),
            return_type,
        })
    }
}

pub(crate) fn reactive_derived(
    attr: ReactiveDerivedAttr,
    item_trait: ItemTrait,
) -> Result<TokenStream> {
    let trait_attributes = &item_trait.attrs;
    let visibility = &item_trait.vis;
    let trait_name = &item_trait.ident;
    let module_ident = &attr.derived_module_name;
    let trait_generics = &item_trait.generics;
    let where_clause = &item_trait.generics.where_clause;

    let trait_fns: Vec<ReactiveDerivedTraitFn> = item_trait
        .items
        .iter()
        .map(ReactiveDerivedTraitFn::new)
        .collect::<Result<Vec<_>>>()?;

    let get_trait_methods: Vec<TraitItemFn> = trait_fns
        .iter()
        .map(|trait_fn| {
            let get_method_ident = &trait_fn.get_method_ident;
            let return_type = &trait_fn.return_type;
            parse_quote! {
                fn #get_method_ident(&self) -> rsconnect::ComputedRef<'_, #return_type>;
            }
        })
        .collect();

    let signal_fields: Vec<Field> = trait_fns
        .iter()
        .map(|trait_fn| {
            let signal_ident = &trait_fn.signal_ident;
            let return_type = &trait_fn.return_type;
            parse_quote! {
                #signal_ident: rsconnect::Computed<#return_type>
            }
        })
        .collect();

    let calculate_trait_methods: Vec<TraitItemFn> = trait_fns
        .iter()
        .map(|trait_fn| {
            let calculate_method_ident = &trait_fn.calculate_method_ident;
            let return_type = &trait_fn.return_type;
            parse_quote! {
                fn #calculate_method_ident(&self) -> #return_type;
            }
        })
        .collect();

    let returned_types_associated_types: Vec<TraitItemType> = trait_fns
        .iter()
        .map(|trait_fn| {
            let calculate_method_ident = &trait_fn.calculate_method_ident;
            parse_quote! {
                type #calculate_method_ident;
            }
        })
        .collect();

    // ReturnedTypes parameters: the trait's parameter names with bounds
    // dropped - they only carry associated types, which need no bounds.
    let returned_types_params: Vec<GenericParam> = item_trait
        .generics
        .params
        .iter()
        .map(|param| match param {
            GenericParam::Type(type_param) => {
                let ident = &type_param.ident;
                parse_quote! { #ident }
            }
            other => other.clone(),
        })
        .collect();

    let returned_types_generics = if returned_types_params.is_empty() {
        quote! {}
    } else {
        quote! { <#(#returned_types_params),*> }
    };

    Ok(quote! {
        #visibility trait #trait_name #trait_generics #where_clause {
            #(#get_trait_methods)*
        }
        #visibility mod #module_ident {
            use super::*;
            #(#trait_attributes)*
            pub struct Struct #trait_generics #where_clause {
                #(#signal_fields,)*
            }
            trait Calculation #trait_generics #where_clause {
                #(#calculate_trait_methods)*
            }
            #[allow(non_camel_case_types)]
            trait ReturnedTypes #returned_types_generics {
                #(#returned_types_associated_types)*
            }
        }
    })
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

    fn person_attr() -> ReactiveDerivedAttr {
        ReactiveDerivedAttr {
            derived_module_name: parse_quote!(person_derived),
            reactive_paths: vec![(parse_quote!(person), None, None)],
        }
    }

    #[test]
    fn skeleton_emission() {
        let item: ItemTrait = parse_quote! {
            pub(crate) trait PersonDerived {
                fn full_name(&self) -> String {
                    format!("{} {}", *self.get_first_name(), *self.get_last_name())
                }
            }
        };

        let result = reactive_derived(person_attr(), item).unwrap().to_string();

        let expected = quote! {
            pub(crate) trait PersonDerived {
                fn get_full_name(&self) -> rsconnect::ComputedRef<'_, String>;
            }
            pub(crate) mod person_derived {
                use super::*;
                pub struct Struct {
                    signal_full_name: rsconnect::Computed<String>,
                }
                trait Calculation {
                    fn calculate_full_name(&self) -> String;
                }
                #[allow(non_camel_case_types)]
                trait ReturnedTypes {
                    type calculate_full_name;
                }
            }
        }
        .to_string();

        assert_eq!(canonical_items(&result), canonical_items(&expected));
    }

    #[test]
    fn rejects_mut_self() {
        let item: ItemTrait = parse_quote! {
            pub(crate) trait PersonDerived {
                fn full_name(&mut self) -> String { String::new() }
            }
        };
        let err = reactive_derived(person_attr(), item).unwrap_err();
        assert!(err.to_string().contains("should be &self"));
    }

    #[test]
    fn rejects_value_self() {
        let item: ItemTrait = parse_quote! {
            pub(crate) trait PersonDerived {
                fn full_name(self) -> String { String::new() }
            }
        };
        let err = reactive_derived(person_attr(), item).unwrap_err();
        assert!(err.to_string().contains("should be &self"));
    }

    #[test]
    fn rejects_extra_argument() {
        let item: ItemTrait = parse_quote! {
            pub(crate) trait PersonDerived {
                fn full_name(&self, age: u32) -> String { String::new() }
            }
        };
        let err = reactive_derived(person_attr(), item).unwrap_err();
        assert!(err.to_string().contains("exactly 1 input"));
    }

    #[test]
    fn rejects_missing_body() {
        let item: ItemTrait = parse_quote! {
            pub(crate) trait PersonDerived {
                fn full_name(&self) -> String;
            }
        };
        let err = reactive_derived(person_attr(), item).unwrap_err();
        assert!(err.to_string().contains("must have a definition"));
    }

    #[test]
    fn rejects_impl_trait_return() {
        let item: ItemTrait = parse_quote! {
            pub(crate) trait PersonDerived {
                fn full_name(&self) -> impl std::fmt::Display { String::new() }
            }
        };
        let err = reactive_derived(person_attr(), item).unwrap_err();
        assert!(err.to_string().contains("exact type"));
    }

    #[test]
    fn rejects_reference_return() {
        let item: ItemTrait = parse_quote! {
            pub(crate) trait PersonDerived {
                fn full_name(&self) -> &str { "x" }
            }
        };
        let err = reactive_derived(person_attr(), item).unwrap_err();
        assert!(err.to_string().contains("owned values"));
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
