use crate::attr_reactive_derived::ReactiveDerivedAttr;
use proc_macro2::TokenStream;
use quote::{format_ident, quote};
use syn::Generics;
use syn::{
    Block, Error, Field, FnArg, GenericParam, Ident, ImplItemFn, ImplItemType, ItemTrait, Result,
    ReturnType, TraitItem, TraitItemFn, TraitItemType, Type, parse_quote, spanned::Spanned,
};

struct ReactiveDerivedTraitFn {
    method_ident: Ident,
    signal_ident: Ident,
    get_method_ident: Ident,
    calculate_method_ident: Ident,
    return_type: Type,
    fn_block: Block,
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

        let fn_block = trait_fn.default.clone().ok_or_else(|| {
            Error::new(
                trait_fn.sig.span(),
                "Trait functions must have a definition",
            )
        })?;

        let field_ident = &trait_fn.sig.ident;
        Ok(Self {
            method_ident: field_ident.clone(),
            signal_ident: format_ident!("signal_{}", field_ident),
            get_method_ident: format_ident!("get_{}", field_ident),
            calculate_method_ident: format_ident!("calculate_{}", field_ident),
            return_type,
            fn_block,
        })
    }
}

fn merge_generic_params(generics_list: &[&Generics]) -> Generics {
    let mut lifetime_index = 0;
    let mut type_index = 0;
    let mut const_index = 0;
    let mut generics = Generics::default();
    for current_generics in generics_list {
        for param in &current_generics.params {
            match param {
                GenericParam::Lifetime(_) => {
                    generics.params.insert(lifetime_index, param.clone());
                    lifetime_index += 1;
                    type_index += 1;
                    const_index += 1;
                }
                GenericParam::Type(_) => {
                    generics.params.insert(type_index, param.clone());
                    type_index += 1;
                    const_index += 1;
                }
                GenericParam::Const(_) => {
                    generics.params.insert(const_index, param.clone());
                    const_index += 1;
                }
            }
        }
    }
    generics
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

    let derived_fn_ident = format_ident!("derived_{}", module_ident);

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

    let trait_type_params: Vec<Ident> = item_trait
        .generics
        .params
        .iter()
        .filter_map(|param| {
            if let GenericParam::Type(type_param) = param {
                Some(type_param.ident.clone())
            } else {
                None
            }
        })
        .collect();

    let trait_type_generics: Generics = if trait_type_params.is_empty() {
        Default::default()
    } else {
        parse_quote! { <#(#trait_type_params),*> }
    };

    let clone_lets: Vec<TokenStream> = trait_fns
        .iter()
        .map(|trait_fn| {
            let reactive_ident = format_ident!("reactive_{}", trait_fn.method_ident);
            quote! {
                let #reactive_ident = reactive.downgrade();
            }
        })
        .collect();

    let signal_idents: Vec<&Ident> = trait_fns
        .iter()
        .map(|trait_fn| &trait_fn.signal_ident)
        .collect();

    let memo_tuple_items: Vec<TokenStream> = trait_fns
        .iter()
        .map(|trait_fn| {
            let reactive_ident = format_ident!("reactive_{}", trait_fn.method_ident);
            let calculate_method_ident = &trait_fn.calculate_method_ident;
            quote! {
                rsconnect::memo(move || {
                    <Reactive as rsconnect::ReactiveSource>::from_weak(&#reactive_ident)
                        .expect("reactive object outlives its derived memos")
                        .#calculate_method_ident()
                })
            }
        })
        .collect();

    let (struct_impl_generics, struct_passed_generics, _) = item_trait.generics.split_for_impl();

    let returned_types_impl_associated_types: Vec<ImplItemType> = trait_fns
        .iter()
        .map(|trait_fn| {
            let ReactiveDerivedTraitFn {
                calculate_method_ident,
                return_type,
                ..
            } = trait_fn;
            parse_quote! {
                type #calculate_method_ident = #return_type;
            }
        })
        .collect();

    let trait_impls: Vec<TokenStream> = attr
        .reactive_paths
        .iter()
        .map(|(reactive_path, reactive_generics, passed_generics)| {
            let full_reactive_generics = reactive_generics.clone().unwrap_or_default();
            let (reactive_impl_generics, reactive_passed_generics, _) =
                full_reactive_generics.split_for_impl();

            let full_returned_types_generics_array = [&trait_type_generics, &full_reactive_generics];
            let full_returned_types_generics =
                merge_generic_params(full_returned_types_generics_array.as_slice());

            let (returned_types_impl_generics, _, _) =
                full_returned_types_generics.split_for_impl();

            let calculation_impl_methods: Vec<ImplItemFn> = trait_fns
                .iter()
                .map(|trait_fn| {
                    let ReactiveDerivedTraitFn {
                        calculate_method_ident,
                        fn_block,
                        ..
                    } = trait_fn;
                    parse_quote! {
                        fn #calculate_method_ident(&self) -> <Self as ReturnedTypes #passed_generics>::#calculate_method_ident #fn_block
                    }
                })
                .collect();

            let derived_trait_impl_methods: Vec<ImplItemFn> = trait_fns
                .iter()
                .map(|trait_fn| {
                    let ReactiveDerivedTraitFn {
                        get_method_ident,
                        signal_ident,
                        calculate_method_ident,
                        ..
                    } = trait_fn;
                    parse_quote! {
                        #[allow(private_interfaces)]
                        fn #get_method_ident(&self) -> rsconnect::ComputedRef<'_, <Self as ReturnedTypes #passed_generics>::#calculate_method_ident> {
                            self.#derived_fn_ident().#signal_ident.read()
                        }
                    }
                })
                .collect();

            quote! {
                impl #returned_types_impl_generics ReturnedTypes #trait_type_generics
                    for #reactive_path::Reactive #reactive_passed_generics
                {
                    #(#returned_types_impl_associated_types)*
                }
                impl #reactive_impl_generics Calculation #passed_generics
                    for #reactive_path::Reactive #reactive_passed_generics
                {
                    #(#calculation_impl_methods)*
                }
                impl #reactive_impl_generics #trait_name #passed_generics
                    for #reactive_path::Reactive #reactive_passed_generics
                {
                    #(#derived_trait_impl_methods)*
                }
            }
        })
        .collect();

    Ok(quote! {
        #visibility trait #trait_name #trait_generics #where_clause {
            #(#get_trait_methods)*
        }
        #visibility mod #module_ident {
            use super::*;
            #(#trait_attributes)*
            pub struct Struct #trait_generics #where_clause {
                scope: rsconnect::Scope,
                #(#signal_fields,)*
            }
            impl #struct_impl_generics Struct #struct_passed_generics {
                #[allow(private_bounds)]
                pub fn new<Reactive: Calculation #trait_type_generics + rsconnect::ReactiveSource + 'static>(reactive: Reactive) -> Self {
                    #(#clone_lets)*
                    // All memos are created inside a dedicated scope owned by
                    // this Struct; Drop disposes it when the Struct is dropped.
                    let ((#(#signal_idents,)*) , scope) =
                        rsconnect::scope_with(move || {
                            (#(#memo_tuple_items,)*)
                        });
                    Self {
                        scope,
                        #(#signal_idents,)*
                    }
                }
            }
            impl #trait_generics Drop for Struct #struct_passed_generics #where_clause {
                fn drop(&mut self) {
                    self.scope.dispose();
                }
            }
            trait Calculation #trait_generics #where_clause {
                #(#calculate_trait_methods)*
            }
            #[allow(non_camel_case_types)]
            trait ReturnedTypes #trait_type_generics {
                #(#returned_types_associated_types)*
            }
            #(#trait_impls)*
        }
    })
}

#[cfg(test)]
mod reactive_derived_macro_tests {
    use super::*;
    use pretty_assertions::assert_eq;
    use quote::quote;
    use syn::parse_quote;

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
                    scope: rsconnect::Scope,
                    signal_full_name: rsconnect::Computed<String>,
                }
                impl Struct {
                    #[allow(private_bounds)]
                    pub fn new<Reactive: Calculation + rsconnect::ReactiveSource + 'static>(reactive: Reactive) -> Self {
                        let reactive_full_name = reactive.downgrade();
                        let ((signal_full_name,) , scope) =
                            rsconnect::scope_with(move || {
                                (rsconnect::memo(move || {
                                    <Reactive as rsconnect::ReactiveSource>::from_weak(&reactive_full_name)
                                        .expect("reactive object outlives its derived memos")
                                        .calculate_full_name()
                                }),)
                            });
                        Self {
                            scope,
                            signal_full_name,
                        }
                    }
                }
                impl Drop for Struct {
                    fn drop(&mut self) {
                        self.scope.dispose();
                    }
                }
                trait Calculation {
                    fn calculate_full_name(&self) -> String;
                }
                #[allow(non_camel_case_types)]
                trait ReturnedTypes {
                    type calculate_full_name;
                }
                impl ReturnedTypes for person::Reactive {
                    type calculate_full_name = String;
                }
                impl Calculation for person::Reactive {
                    fn calculate_full_name(&self) -> <Self as ReturnedTypes>::calculate_full_name {
                        format!("{} {}", *self.get_first_name(), *self.get_last_name())
                    }
                }
                impl PersonDerived for person::Reactive {
                    #[allow(private_interfaces)]
                    fn get_full_name(&self) -> rsconnect::ComputedRef<'_, <Self as ReturnedTypes>::calculate_full_name> {
                        self.derived_person_derived().signal_full_name.read()
                    }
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
    fn accepts_reference_return() {
        let item: ItemTrait = parse_quote! {
            pub(crate) trait PersonDerived {
                fn full_name(&self) -> &'static str { "x" }
            }
        };
        assert!(reactive_derived(person_attr(), item).is_ok());
    }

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
            pub(crate) trait BusinessDerived<Address: ToString + PartialEq + 'static> {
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
            pub(crate) trait BusinessDerived<Address: ToString + PartialEq + 'static> {
                fn get_total_revenue_dollar(&self) -> rsconnect::ComputedRef<'_, f32>;
                fn get_total_cost_dollar(&self) -> rsconnect::ComputedRef<'_, f32>;
                fn get_profit_dollar(&self) -> rsconnect::ComputedRef<'_, f32>;
                fn get_address(&self) -> rsconnect::ComputedRef<'_, Address>;
            }
            pub(crate) mod business_derived {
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
                    pub fn new<Reactive: Calculation<Address> + rsconnect::ReactiveSource + 'static>(reactive: Reactive) -> Self {
                        let reactive_total_revenue_dollar = reactive.downgrade();
                        let reactive_total_cost_dollar = reactive.downgrade();
                        let reactive_profit_dollar = reactive.downgrade();
                        let reactive_address = reactive.downgrade();
                        let ((signal_total_revenue_dollar, signal_total_cost_dollar, signal_profit_dollar, signal_address,) , scope) =
                            rsconnect::scope_with(move || {
                                (
                                    rsconnect::memo(move || {
                                        <Reactive as rsconnect::ReactiveSource>::from_weak(&reactive_total_revenue_dollar)
                                            .expect("reactive object outlives its derived memos")
                                            .calculate_total_revenue_dollar()
                                    }),
                                    rsconnect::memo(move || {
                                        <Reactive as rsconnect::ReactiveSource>::from_weak(&reactive_total_cost_dollar)
                                            .expect("reactive object outlives its derived memos")
                                            .calculate_total_cost_dollar()
                                    }),
                                    rsconnect::memo(move || {
                                        <Reactive as rsconnect::ReactiveSource>::from_weak(&reactive_profit_dollar)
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
                trait Calculation<Address: ToString + PartialEq + 'static> {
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
                    fn calculate_total_revenue_dollar(&self) -> <Self as ReturnedTypes<Data::Address>>::calculate_total_revenue_dollar {
                        (*self.get_items_sold() as f32) * *self.get_item_price_dollar()
                    }
                    fn calculate_total_cost_dollar(&self) -> <Self as ReturnedTypes<Data::Address>>::calculate_total_cost_dollar {
                        (*self.get_items_produced() as f32) * *self.get_item_cost_dollar()
                    }
                    fn calculate_profit_dollar(&self) -> <Self as ReturnedTypes<Data::Address>>::calculate_profit_dollar {
                        *self.get_total_revenue_dollar() - *self.get_total_cost_dollar()
                    }
                    fn calculate_address(&self) -> <Self as ReturnedTypes<Data::Address>>::calculate_address {
                        self.get_data().get_address()
                    }
                }
                impl<Name: AsRef<str> + 'static, Data: BusinessData> BusinessDerived<Data::Address>
                    for business::Reactive<Name, Data>
                {
                    #[allow(private_interfaces)]
                    fn get_total_revenue_dollar(&self) -> rsconnect::ComputedRef<'_, <Self as ReturnedTypes<Data::Address>>::calculate_total_revenue_dollar> {
                        self.derived_business_derived().signal_total_revenue_dollar.read()
                    }
                    #[allow(private_interfaces)]
                    fn get_total_cost_dollar(&self) -> rsconnect::ComputedRef<'_, <Self as ReturnedTypes<Data::Address>>::calculate_total_cost_dollar> {
                        self.derived_business_derived().signal_total_cost_dollar.read()
                    }
                    #[allow(private_interfaces)]
                    fn get_profit_dollar(&self) -> rsconnect::ComputedRef<'_, <Self as ReturnedTypes<Data::Address>>::calculate_profit_dollar> {
                        self.derived_business_derived().signal_profit_dollar.read()
                    }
                    #[allow(private_interfaces)]
                    fn get_address(&self) -> rsconnect::ComputedRef<'_, <Self as ReturnedTypes<Data::Address>>::calculate_address> {
                        self.derived_business_derived().signal_address.read()
                    }
                }
            }
        }
        .to_string();

        assert_eq!(canonical_items(&result), canonical_items(&expected));
    }

    #[test]
    fn one_generic_constructor_serves_every_path() {
        let attr = ReactiveDerivedAttr {
            derived_module_name: parse_quote!(business_derived),
            reactive_paths: vec![
                (
                    parse_quote!(business),
                    Some(parse_quote!(<Name: AsRef<str> + 'static, Data: BusinessData>)),
                    Some(parse_quote!(<Data::Address>)),
                ),
                (parse_quote!(sales), None, None),
            ],
        };
        let item: ItemTrait = parse_quote! {
            pub(crate) trait BusinessDerived {
                fn revenue(&self) -> f32 {
                    0.0
                }
            }
        };
        let result = reactive_derived(attr, item).unwrap().to_string();
        let items = canonical_items(&result);
        assert_eq!(items.iter().filter(|i| i.contains("pub fn new")).count(), 1);
        let module_item = items.iter().find(|i| i.contains("pub fn new")).unwrap();
        let after_new = module_item.split("pub fn new").nth(1).unwrap();
        assert!(after_new.trim_start().starts_with('<'));
        assert!(after_new.contains("Calculation"));
    }

    #[test]
    fn merge_generic_params_orders_lifetimes_types_consts() {
        fn names(generics: &Generics) -> Vec<String> {
            generics
                .params
                .iter()
                .map(|param| match param {
                    GenericParam::Lifetime(lifetime) => lifetime.lifetime.to_string(),
                    GenericParam::Type(type_param) => type_param.ident.to_string(),
                    GenericParam::Const(const_param) => const_param.ident.to_string(),
                })
                .collect()
        }

        let first: Generics = parse_quote! { <'a, Address> };
        let second: Generics = parse_quote! { <'b, Name: AsRef<str>, const N: usize> };
        assert_eq!(
            names(&merge_generic_params(&[&first, &second])),
            vec!["'a", "'b", "Address", "Name", "N"]
        );

        let trait_params: Generics = parse_quote! { <Address> };
        let reactive_params: Generics = parse_quote! { <Name: AsRef<str>, Data: BusinessData> };
        assert_eq!(
            names(&merge_generic_params(&[&trait_params, &reactive_params])),
            vec!["Address", "Name", "Data"]
        );
    }

    #[test]
    fn multiple_reactive_paths_each_get_their_impls() {
        let attr = ReactiveDerivedAttr {
            derived_module_name: parse_quote!(business_derived),
            reactive_paths: vec![
                (
                    parse_quote!(business),
                    Some(parse_quote!(<Name: AsRef<str> + 'static, Data: BusinessData>)),
                    Some(parse_quote!(<Data::Address>)),
                ),
                (parse_quote!(sales), None, None),
            ],
        };
        let item: ItemTrait = parse_quote! {
            pub(crate) trait BusinessDerived {
                fn revenue(&self) -> f32 {
                    0.0
                }
            }
        };
        let result = reactive_derived(attr, item).unwrap().to_string();
        let compact: String = canonical_items(&result)
            .join(" ")
            .chars()
            .filter(|c| !c.is_whitespace())
            .collect();
        assert_eq!(compact.matches("pubfnnew").count(), 1);
        assert_eq!(compact.matches("forbusiness::Reactive").count(), 3);
        assert_eq!(compact.matches("forsales::Reactive").count(), 3);
    }
}

