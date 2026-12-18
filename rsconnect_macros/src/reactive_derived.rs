use crate::attr_reactive_derived::ReactiveDerivedAttr;
use proc_macro2::TokenStream;
use quote::{format_ident, quote};
use syn::fold::{Fold, fold_type};
use syn::{
    Block, Error, Field, FnArg, GenericArgument, GenericParam, Ident, ImplItemFn, ImplItemType,
    ItemTrait, PathArguments, Result, ReturnType, TraitItem, TraitItemFn, TraitItemType, Type,
    TypeParamBound, parse_quote, spanned::Spanned,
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

// Substitutes the derived trait's type parameters with the arguments passed
// to it (e.g. `Address` -> `Data::Address`) so a getter's declared return
// type can be instantiated for a concrete parent reactive. Positional: the
// Nth type parameter maps to the Nth passed argument, exactly as the compiler
// instantiates generics. Not bound analysis - just applying what the attr
// already states.
struct ParamInstantiator {
    replacements: Vec<(Ident, Type)>,
}

impl Fold for ParamInstantiator {
    fn fold_type(&mut self, ty: Type) -> Type {
        if let Type::Path(path) = &ty
            && path.qself.is_none()
            && path.path.segments.len() == 1
        {
            let ident = &path.path.segments[0].ident;
            if let Some((_, replacement)) = self.replacements.iter().find(|(name, _)| name == ident)
            {
                return replacement.clone();
            }
        }
        fold_type(self, ty)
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

    // ---- Part 2: Struct::new and the per-reactive-path trait impls ----

    // One named clone and one memo per method. The clone is a cheap `Rc`
    // handle copy; the memo closure holds it and dispatches at evaluation
    // time through the `Calculation` trait on the parent reactive.
    let clone_lets: Vec<TokenStream> = trait_fns
        .iter()
        .map(|trait_fn| {
            let reactive_ident = format_ident!("reactive_{}", trait_fn.method_ident);
            quote! {
                let #reactive_ident = reactive.clone();
            }
        })
        .collect();

    let memo_fields: Vec<TokenStream> = trait_fns
        .iter()
        .map(|trait_fn| {
            let signal_ident = &trait_fn.signal_ident;
            let reactive_ident = format_ident!("reactive_{}", trait_fn.method_ident);
            let calculate_method_ident = &trait_fn.calculate_method_ident;
            quote! {
                #signal_ident: rsconnect::memo(move || #reactive_ident.#calculate_method_ident())
            }
        })
        .collect();

    // The `Struct` impl is parameterized by the trait's generics with `'static`
    // added to each type param: memo construction requires `T: 'static`.
    let mut struct_impl_generics = item_trait.generics.clone();
    for param in &mut struct_impl_generics.params {
        if let GenericParam::Type(type_param) = param {
            type_param.bounds.push(parse_quote! {'static});
        }
    }
    let (struct_impl_generics, struct_passed_generics, _) = struct_impl_generics.split_for_impl();

    // `Struct::new` takes a clone of the parent reactive. Built from the first
    // reactive path; its parameter list is the attr's middle generics with the
    // associated-type equality binding attached to the parent's data bound.
    // That binding (`Data: BusinessData<Address = Address>`) is only valid
    // here, inside `impl<... Address ...> Struct<Address>`, where the trait's
    // type parameter is in scope - it ties the parent's associated type to the
    // memo field's type, which the memo results must match. It is derived from
    // the attr's passed args: a path `Base::Assoc` names the parent param
    // (`Base`) and the associated type (`Assoc`), tied to the trait's matching
    // type parameter as the binding's value.
    let struct_impl_block: Option<TokenStream> =
        attr.reactive_paths
            .first()
            .map(|(path, middle_generics, passed_generics)| {
                let middle_generics = middle_generics.clone().unwrap_or_default();
                let (_, middle_passed_generics, _) = middle_generics.split_for_impl();

                let mut struct_new_generics = middle_generics.clone();
                if let Some(passed_generics) = passed_generics {
                    for arg in &passed_generics.args {
                        if let GenericArgument::Type(Type::Path(arg_path)) = arg
                            && arg_path.path.segments.len() >= 2
                        {
                            let base_ident = &arg_path.path.segments[0].ident;
                            let assoc_ident = &arg_path.path.segments.last().unwrap().ident;
                            let value_ident = item_trait
                                .generics
                                .params
                                .iter()
                                .find_map(|param| {
                                    if let GenericParam::Type(type_param) = param
                                        && type_param.ident == *assoc_ident
                                    {
                                        Some(type_param.ident.clone())
                                    } else {
                                        None
                                    }
                                })
                                .unwrap_or_else(|| assoc_ident.clone());
                            for param in &mut struct_new_generics.params {
                                if let GenericParam::Type(type_param) = param
                                    && type_param.ident == *base_ident
                                {
                                    for bound in &mut type_param.bounds {
                                        if let TypeParamBound::Trait(trait_bound) = bound
                                            && let Some(last_segment) =
                                                trait_bound.path.segments.last_mut()
                                        {
                                            match &mut last_segment.arguments {
                                                PathArguments::AngleBracketed(angle_bracketed) => {
                                                    angle_bracketed.args.push(parse_quote! {
                                                        #assoc_ident = #value_ident
                                                    });
                                                }
                                                PathArguments::None => {
                                                    last_segment.arguments =
                                                        PathArguments::AngleBracketed(
                                                            parse_quote! {
                                                                <#assoc_ident = #value_ident>
                                                            },
                                                        );
                                                }
                                                PathArguments::Parenthesized(_) => {}
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
                let (struct_new_generics, _, _) = struct_new_generics.split_for_impl();

                quote! {
                    impl #struct_impl_generics Struct #struct_passed_generics {
                        pub fn new #struct_new_generics(
                            reactive: #path::Reactive #middle_passed_generics
                        ) -> Self {
                            #(#clone_lets)*
                            Self {
                                #(#memo_fields,)*
                            }
                        }
                    }
                }
            });

    // The three trait impls, one set per reactive path: `ReturnedTypes`
    // (associated-type assignments), `Calculation` (projection signatures +
    // user bodies verbatim), and the public derived trait (getters reading the
    // memos through the parent's public accessor).
    let path_impls: Vec<TokenStream> = attr
        .reactive_paths
        .iter()
        .map(|(path, middle_generics, passed_generics)| {
            let middle_generics = middle_generics.clone().unwrap_or_default();
            let (middle_impl_generics, middle_passed_generics, _) =
                middle_generics.split_for_impl();
            let passed_generics_ts = quote! { #passed_generics };

            // `ReturnedTypes` impl header: the trait's parameter names (bounds
            // dropped - associated types need no bounds) then the parent's
            // generics, verbatim.
            let mut returned_types_impl_generics = middle_generics.clone();
            for (index, param) in returned_types_params.iter().enumerate() {
                returned_types_impl_generics.params.insert(index, param.clone());
            }
            let (returned_types_impl_generics, _, _) =
                returned_types_impl_generics.split_for_impl();

            let returned_types_impl_associated_types: Vec<ImplItemType> = trait_fns
                .iter()
                .map(|trait_fn| {
                    let calculate_method_ident = &trait_fn.calculate_method_ident;
                    let return_type = &trait_fn.return_type;
                    parse_quote! {
                        type #calculate_method_ident = #return_type;
                    }
                })
                .collect();

            // `Calculation` impl: each signature is a projection the type
            // system resolves through the `ReturnedTypes` impl above; bodies
            // are the user's, verbatim, running on `&Reactive` at memo
            // evaluation time through the parent's public API.
            let calculation_impl_methods: Vec<ImplItemFn> = trait_fns
                .iter()
                .map(|trait_fn| {
                    let calculate_method_ident = &trait_fn.calculate_method_ident;
                    let fn_block = &trait_fn.fn_block;
                    parse_quote! {
                        fn #calculate_method_ident(&self) -> <Self as ReturnedTypes #passed_generics_ts>::#calculate_method_ident #fn_block
                    }
                })
                .collect();

            // Public derived-trait impl: getters instantiate the trait's type
            // parameters with the passed arguments, then read the memo through
            // `derived_<module>()` - the parent's public accessor. Nothing
            // from the main module's internals is named here.
            let derived_fn_ident = format_ident!("derived_{}", module_ident);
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
            let passed_arg_types: Vec<Type> = passed_generics
                .as_ref()
                .map(|args| {
                    args.args
                        .iter()
                        .filter_map(|arg| {
                            if let GenericArgument::Type(ty) = arg {
                                Some(ty.clone())
                            } else {
                                None
                            }
                        })
                        .collect()
                })
                .unwrap_or_default();
            let replacements: Vec<(Ident, Type)> =
                trait_type_params.into_iter().zip(passed_arg_types).collect();
            let derived_trait_impl_methods: Vec<ImplItemFn> = trait_fns
                .iter()
                .map(|trait_fn| {
                    let get_method_ident = &trait_fn.get_method_ident;
                    let signal_ident = &trait_fn.signal_ident;
                    let instantiated_return_type = ParamInstantiator {
                        replacements: replacements.clone(),
                    }
                    .fold_type(trait_fn.return_type.clone());
                    parse_quote! {
                        fn #get_method_ident(&self) -> rsconnect::ComputedRef<'_, #instantiated_return_type> {
                            self.#derived_fn_ident().#signal_ident.read()
                        }
                    }
                })
                .collect();

            quote! {
                impl #returned_types_impl_generics ReturnedTypes #returned_types_generics
                    for #path::Reactive #middle_passed_generics
                {
                    #(#returned_types_impl_associated_types)*
                }
                impl #middle_impl_generics Calculation #passed_generics_ts
                    for #path::Reactive #middle_passed_generics
                {
                    #(#calculation_impl_methods)*
                }
                impl #middle_impl_generics #trait_name #passed_generics_ts
                    for #path::Reactive #middle_passed_generics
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
                #(#signal_fields,)*
            }
            #struct_impl_block
            trait Calculation #trait_generics #where_clause {
                #(#calculate_trait_methods)*
            }
            #[allow(non_camel_case_types)]
            trait ReturnedTypes #returned_types_generics {
                #(#returned_types_associated_types)*
            }
            #(#path_impls)*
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
                impl Struct {
                    pub fn new(reactive: person::Reactive) -> Self {
                        let reactive_full_name = reactive.clone();
                        Self {
                            signal_full_name: rsconnect::memo(move || reactive_full_name.calculate_full_name()),
                        }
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
                    fn get_full_name(&self) -> rsconnect::ComputedRef<'_, String> {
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
                        reactive: business::Reactive<Name, Data>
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

    // ---- Bug demonstrations for the concerns raised at 0006 completion ----
    // Each test asserts the DESIRED behavior and currently FAILS. They are
    // #[ignore]d until the decisions are made; see project-management.

    #[test]
    #[ignore]
    fn associated_type_binding_follows_trait_param_name() {
        let attr = ReactiveDerivedAttr {
            derived_module_name: parse_quote!(business_derived),
            reactive_paths: vec![(
                parse_quote!(business),
                Some(parse_quote!(<Name: AsRef<str> + 'static, Data: BusinessData>)),
                Some(parse_quote!(<Data::Address>)),
            )],
        };
        let item: ItemTrait = parse_quote! {
            pub(crate) trait BusinessDerived<Addr: ToString + PartialEq> {
                fn address(&self) -> Addr {
                    self.get_data().get_address()
                }
            }
        };
        let result = reactive_derived(attr, item).unwrap().to_string();
        // Desired: the binding attached to Struct::new ties BusinessData's
        // associated type `Address` to the trait's parameter `Addr`:
        // `Data: BusinessData<Address = Addr>`. The generator currently
        // derives both sides from the passed-arg path's last segment, so it
        // emits `<Address = Address>` - `Address` is not in scope there
        // (the parameter is `Addr`), so the generated code does not compile.
        assert!(
            canonical_items(&result)
                .iter()
                .any(|item| item.contains("BusinessData < Address = Addr >"))
        );
    }

    #[test]
    #[ignore]
    fn passed_args_must_cover_every_type_param() {
        let attr = ReactiveDerivedAttr {
            derived_module_name: parse_quote!(business_derived),
            reactive_paths: vec![(
                parse_quote!(business),
                Some(parse_quote!(<Name: AsRef<str> + 'static, Data: BusinessData>)),
                Some(parse_quote!(<Data::Address>)),
            )],
        };
        let item: ItemTrait = parse_quote! {
            pub(crate) trait BusinessDerived<
                Address: ToString + PartialEq,
                Other: ToString + PartialEq,
            > {
                fn address(&self) -> Address {
                    self.get_data().get_address()
                }
                fn other(&self) -> Other {
                    unimplemented!()
                }
            }
        };
        let result = reactive_derived(attr, item);
        // Desired: a clear macro error - the attr passes one argument for two
        // type parameters, so `Other` cannot be instantiated in getter
        // signatures. Currently the generator silently emits a bare `Other`,
        // which fails to compile far away, inside macro expansion.
        assert!(result.is_err());
    }

    #[test]
    #[ignore]
    fn every_reactive_path_gets_a_constructor() {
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
        // Desired: both paths are wired - the module can build its Struct
        // from a `sales::Reactive` too. Currently `Struct::new` is emitted
        // from the first path only; the second path's trait impls dangle
        // without a constructor (the attr grammar accepts multiple paths).
        assert_eq!(result.matches("pub fn new").count(), 2);
    }

    #[test]
    #[ignore]
    fn memoizable_return_types_need_partial_eq() {
        let attr = ReactiveDerivedAttr {
            derived_module_name: parse_quote!(business_derived),
            reactive_paths: vec![(
                parse_quote!(business),
                Some(parse_quote!(<Name: AsRef<str> + 'static, Data: BusinessData>)),
                Some(parse_quote!(<Data::Address>)),
            )],
        };
        // Minimal bounds, mirroring the hand-written reference's public
        // trait (test.rs declares `BusinessDerived<Address: ToString>`).
        let item: ItemTrait = parse_quote! {
            pub(crate) trait BusinessDerived<Address: ToString> {
                fn address(&self) -> Address {
                    self.get_data().get_address()
                }
            }
        };
        let result = reactive_derived(attr, item);
        // Desired: a clear macro error - memoized outputs need
        // `T: PartialEq + 'static` for dirty checks, and the generated
        // `Struct<Address: ToString>` cannot build its memos. Currently the
        // generator accepts it and the failure surfaces as trait-bound
        // errors deep inside macro expansion. (Alternative resolution:
        // document the bound as a user contract - then this test goes away.)
        assert!(result.is_err());
    }
}
