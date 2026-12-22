use crate::attr_reactive::ReactiveAttr;
use proc_macro2::TokenStream;
use quote::{format_ident, quote};
use syn::{Error, Field, ImplItemFn, ItemStruct, Result, parse_quote, spanned::Spanned};

pub(crate) fn reactive(attr: ReactiveAttr, item_struct: ItemStruct) -> Result<TokenStream> {
    let struct_name = &item_struct.ident;
    let visibility = &item_struct.vis;
    let module_name = &attr.module_name;
    let struct_generics = &item_struct.generics;
    let struct_attributes = &item_struct.attrs;
    let (_, passed_generics, where_clause) = item_struct.generics.split_for_impl();

    let mut signal_fields: Vec<Field> = vec![];
    let mut signal_idents: Vec<syn::Ident> = vec![];
    let mut init_signal_values: Vec<TokenStream> = vec![];
    let mut reactive_data_get_methods: Vec<ImplItemFn> = vec![];
    let mut reactive_data_change_methods: Vec<ImplItemFn> = vec![];
    let mut reactive_data_get_mut_methods: Vec<ImplItemFn> = vec![];
    let mut wrapper_get_methods: Vec<ImplItemFn> = vec![];
    let mut wrapper_change_methods: Vec<ImplItemFn> = vec![];
    let mut wrapper_get_mut_methods: Vec<ImplItemFn> = vec![];
    let mut reactive_borrow_change_methods: Vec<ImplItemFn> = vec![];
    let mut into_field_inits: Vec<TokenStream> = vec![];
    let mut sync_from_field_updates: Vec<TokenStream> = vec![];
    let mut sync_to_field_updates: Vec<TokenStream> = vec![];
    let mut observe_field_reads: Vec<TokenStream> = vec![];
    let mut field_types: Vec<&syn::Type> = vec![];

    for field in &item_struct.fields {
        let struct_ident = field
            .ident
            .clone()
            .ok_or_else(|| Error::new(item_struct.span(), "Struct fields must have names"))?;
        let signal_ident = format_ident!("signal_{}", struct_ident);
        let get_method_ident = format_ident!("get_{}", struct_ident);
        let get_mut_method_ident = format_ident!("get_mut_{}", struct_ident);
        let change_method_ident = format_ident!("change_{}", struct_ident);
        let ty = &field.ty;
        let field_visibility = &field.vis;

        signal_fields.push(parse_quote! {
            #signal_ident: rsconnect::Signal<#ty>
        });
        signal_idents.push(signal_ident.clone());
        init_signal_values.push(quote! {
            rsconnect::signal(init.#struct_ident)
        });
        reactive_data_get_methods.push(parse_quote! {
            pub(super) fn #get_method_ident(&self) -> rsconnect::SignalReadGuard<'_, #ty> {
                self.#signal_ident.read()
            }
        });
        reactive_data_change_methods.push(parse_quote! {
            pub(super) fn #change_method_ident<F: Fn(&mut #ty) -> ()>(&self, change: F) {
                self.#signal_ident.update(change)
            }
        });
        reactive_data_get_mut_methods.push(parse_quote! {
            pub(super) fn #get_mut_method_ident(&self) -> rsconnect::ReactiveBorrowGuard<#ty> {
                rsconnect::ReactiveBorrowGuard::new(&self.#signal_ident)
            }
        });
        wrapper_get_methods.push(parse_quote! {
            #field_visibility fn #get_method_ident(&self) -> rsconnect::SignalReadGuard<'_, #ty> {
                self.inner.#get_method_ident()
            }
        });
        wrapper_change_methods.push(parse_quote! {
            #field_visibility fn #change_method_ident<F: Fn(&mut #ty) -> ()>(&mut self, change: F) -> &mut Self {
                self.inner.#change_method_ident(change);
                self
            }
        });
        wrapper_get_mut_methods.push(parse_quote! {
            #[allow(dead_code)]
            #field_visibility fn #get_mut_method_ident(&self) -> rsconnect::ReactiveBorrowGuard<#ty> {
                self.inner.#get_mut_method_ident()
            }
        });
        reactive_borrow_change_methods.push(parse_quote! {
            #field_visibility fn #change_method_ident<F: Fn(&mut #ty) -> ()>(&mut self, change: F) -> &mut Self {
                rsconnect::change_reactive_inner_field!(self, #change_method_ident, change);
                self
            }
        });
        into_field_inits.push(quote! {
            #struct_ident: self.#get_method_ident().clone()
        });
        sync_from_field_updates.push(quote! {
            self.#change_method_ident(|value| *value = inert_object.#struct_ident.clone());
        });
        sync_to_field_updates.push(quote! {
            inert_object.#struct_ident = self.#get_method_ident().clone();
        });
        observe_field_reads.push(quote! {
            self.#get_method_ident();
        });
        field_types.push(ty);
    }

    let mut derived_fields: Vec<Field> = vec![];
    let mut init_derived_values: Vec<TokenStream> = vec![];
    let mut two_phase_steps: Vec<TokenStream> = vec![];
    let mut accessors: Vec<ImplItemFn> = vec![];
    let mut derived_idents: Vec<syn::Ident> = vec![];

    for (path, generics) in &attr.derived_paths {
        let last_segment_ident = path
            .segments
            .last()
            .ok_or_else(|| Error::new(path.span(), "Unexpectedly missing path segment"))?
            .ident
            .clone();
        let derived_ident = format_ident!("derived_{}", last_segment_ident);
        derived_idents.push(derived_ident.clone());

        derived_fields.push(parse_quote! {
            pub(super) #derived_ident: std::cell::OnceCell<#path::Struct #generics>
        });
        init_derived_values.push(quote! {
            std::cell::OnceCell::new()
        });
        two_phase_steps.push(quote! {
            let #derived_ident = #path::Struct::new(reactive.clone());
            reactive
                .inner
                .#derived_ident
                .set(#derived_ident)
                .unwrap_or_else(|_| panic!("derived memos set once at construction"));
        });
        accessors.push(parse_quote! {
            pub fn #derived_ident(&self) -> &#path::Struct #generics {
                self.inner
                    .#derived_ident
                    .get()
                    .expect("derived memos initialized in Reactive::new")
            }
        });
    }

    let into_where_clause =
        into_where_clause(item_struct.generics.where_clause.as_ref(), &field_types);

    Ok(quote! {
        #item_struct
        #visibility mod #module_name {
            use super::*;
            pub(super) struct ReactiveData #struct_generics #where_clause {
                scope: rsconnect::Scope,
                #(#signal_fields,)*
                #(#derived_fields,)*
            }
            impl #struct_generics ReactiveData #passed_generics #where_clause {
                pub(super) fn new(init: #struct_name #passed_generics) -> Self {
                    let ((#(#signal_idents,)* #(#derived_idents,)*), scope) =
                        rsconnect::scope_with(move || {
                            (#(#init_signal_values,)* #(#init_derived_values,)*)
                        });
                    Self {
                        scope,
                        #(#signal_idents,)*
                        #(#derived_idents,)*
                    }
                }
                #(#reactive_data_get_methods)*
                #(#reactive_data_change_methods)*
                #(#reactive_data_get_mut_methods)*
            }
            impl #struct_generics Drop for ReactiveData #passed_generics #where_clause {
                fn drop(&mut self) {
                    self.scope.dispose();
                }
            }
            #(#struct_attributes)*
            pub struct Reactive #struct_generics #where_clause {
                pub(super) inner: std::rc::Rc<ReactiveData #passed_generics>,
            }
            pub struct ReactiveWeak #struct_generics #where_clause {
                inner: std::rc::Weak<ReactiveData #passed_generics>,
            }
            impl #struct_generics Reactive #passed_generics #where_clause {
                pub fn downgrade(&self) -> ReactiveWeak #passed_generics #where_clause {
                    ReactiveWeak {
                        inner: std::rc::Rc::downgrade(&self.inner),
                    }
                }
            }
            impl #struct_generics ReactiveWeak #passed_generics #where_clause {
                pub fn upgrade(&self) -> Option<Reactive #passed_generics> {
                    self.inner.upgrade().map(|inner| Reactive { inner })
                }
            }
            impl #struct_generics Clone for Reactive #passed_generics #where_clause {
                fn clone(&self) -> Self {
                    Self {
                        inner: std::rc::Rc::clone(&self.inner),
                    }
                }
            }
            impl #struct_generics rsconnect::ReactiveSource for Reactive #passed_generics #where_clause {
                type Weak = ReactiveWeak #passed_generics;
                fn downgrade(&self) -> Self::Weak {
                    Reactive::downgrade(self)
                }
                fn from_weak(weak: &Self::Weak) -> Option<Self> {
                    ReactiveWeak::upgrade(weak)
                }
            }
            impl #struct_generics Into<#struct_name #passed_generics> for &Reactive #passed_generics #into_where_clause {
                fn into(self) -> #struct_name #passed_generics {
                    #struct_name {
                        #(#into_field_inits),*
                    }
                }
            }
            impl #struct_generics rsconnect::InertSync<#struct_name #passed_generics> for Reactive #passed_generics #into_where_clause {
                fn sync_from(&mut self, inert_object: &#struct_name #passed_generics) {
                    rsconnect::run_action(|| {
                        #(#sync_from_field_updates)*
                    });
                }
                fn sync_to(&self, inert_object: &mut #struct_name #passed_generics) {
                    #(#sync_to_field_updates)*
                }
            }
            impl #struct_generics rsconnect::Observe for Reactive #passed_generics #where_clause {
                fn observe_all(&self) {
                    #(#observe_field_reads)*
                }
            }
            impl #struct_generics rsconnect::AsBorrow for Reactive #passed_generics #where_clause {
                type Borrow = ReactiveBorrow #passed_generics;
                fn as_borrow(inner: rsconnect::Signal<Self>) -> Self::Borrow {
                    ReactiveBorrow { inner }
                }
            }
            pub struct ReactiveBorrow #struct_generics #where_clause {
                inner: rsconnect::Signal<Reactive #passed_generics>,
            }
            impl #struct_generics rsconnect::ReactiveUnsafeInner<rsconnect::Signal<Reactive #passed_generics>> for ReactiveBorrow #passed_generics #where_clause {
                unsafe fn get_inner(&mut self) -> &mut rsconnect::Signal<Reactive #passed_generics> {
                    &mut self.inner
                }
            }
        }
        impl #struct_generics #module_name::Reactive #passed_generics #where_clause {
            pub fn new(init: #struct_name #passed_generics) -> Self {
                let reactive = Self {
                    inner: std::rc::Rc::new(#module_name::ReactiveData::new(init)),
                };
                #(#two_phase_steps)*
                reactive
            }
            #(#wrapper_get_methods)*
            #(#wrapper_change_methods)*
            #(#wrapper_get_mut_methods)*
            #(#accessors)*
        }
        #[allow(dead_code)]
        impl #struct_generics #module_name::ReactiveBorrow #passed_generics #where_clause {
            #(#reactive_borrow_change_methods)*
        }
    })
}

fn into_where_clause(
    struct_where_clause: Option<&syn::WhereClause>,
    field_types: &[&syn::Type],
) -> TokenStream {
    let mut predicates: Vec<TokenStream> = vec![];
    if let Some(where_clause) = struct_where_clause {
        for predicate in &where_clause.predicates {
            predicates.push(quote! { #predicate });
        }
    }
    for ty in field_types {
        predicates.push(quote! {
            for<'__> <#ty as rsconnect::TypeIdentity<'__>>::This: Clone
        });
    }
    if predicates.is_empty() {
        quote! {}
    } else {
        quote! { where #(#predicates),* }
    }
}

#[cfg(test)]
mod reactive_macro_tests {
    use super::*;
    use pretty_assertions::assert_eq;
    use quote::{ToTokens, quote};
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

    #[test]
    fn reactive_business_example() {
        let attr = ReactiveAttr {
            module_name: parse_quote!(business),
            derived_paths: vec![(
                parse_quote!(business_derived),
                Some(parse_quote!(<Data::Address>)),
            )],
        };

        let business_struct: ItemStruct = parse_quote! {
            pub struct Business<Name: AsRef<str> + 'static, Data: BusinessData> {
                pub item_price_dollar: f32,
                pub items_sold: u32,
                pub item_cost_dollar: f32,
                pub items_produced: u32,
                pub name: Name,
                pub data: Data,
            }
        };

        let result = reactive(attr, business_struct).unwrap().to_string();

        let expected = quote! {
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
                    scope: rsconnect::Scope,
                    signal_item_price_dollar: rsconnect::Signal<f32>,
                    signal_items_sold: rsconnect::Signal<u32>,
                    signal_item_cost_dollar: rsconnect::Signal<f32>,
                    signal_items_produced: rsconnect::Signal<u32>,
                    signal_name: rsconnect::Signal<Name>,
                    signal_data: rsconnect::Signal<Data>,
                    pub(super) derived_business_derived: std::cell::OnceCell<business_derived::Struct<Data::Address>>,
                }
                impl<Name: AsRef<str> + 'static, Data: BusinessData> ReactiveData<Name, Data> {
                    pub(super) fn new(init: Business<Name, Data>) -> Self {
                        let ((signal_item_price_dollar, signal_items_sold, signal_item_cost_dollar, signal_items_produced, signal_name, signal_data, derived_business_derived,) , scope) =
                            rsconnect::scope_with(move || {
                                (rsconnect::signal(init.item_price_dollar), rsconnect::signal(init.items_sold), rsconnect::signal(init.item_cost_dollar), rsconnect::signal(init.items_produced), rsconnect::signal(init.name), rsconnect::signal(init.data), std::cell::OnceCell::new(),)
                            });
                        Self {
                            scope,
                            signal_item_price_dollar,
                            signal_items_sold,
                            signal_item_cost_dollar,
                            signal_items_produced,
                            signal_name,
                            signal_data,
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
                    pub(super) fn change_item_price_dollar<F: Fn(&mut f32) -> ()>(&self, change: F) {
                        self.signal_item_price_dollar.update(change)
                    }
                    pub(super) fn change_items_sold<F: Fn(&mut u32) -> ()>(&self, change: F) {
                        self.signal_items_sold.update(change)
                    }
                    pub(super) fn change_item_cost_dollar<F: Fn(&mut f32) -> ()>(&self, change: F) {
                        self.signal_item_cost_dollar.update(change)
                    }
                    pub(super) fn change_items_produced<F: Fn(&mut u32) -> ()>(&self, change: F) {
                        self.signal_items_produced.update(change)
                    }
                    pub(super) fn change_name<F: Fn(&mut Name) -> ()>(&self, change: F) {
                        self.signal_name.update(change)
                    }
                    pub(super) fn change_data<F: Fn(&mut Data) -> ()>(&self, change: F) {
                        self.signal_data.update(change)
                    }
                    pub(super) fn get_mut_item_price_dollar(&self) -> rsconnect::ReactiveBorrowGuard<f32> {
                        rsconnect::ReactiveBorrowGuard::new(&self.signal_item_price_dollar)
                    }
                    pub(super) fn get_mut_items_sold(&self) -> rsconnect::ReactiveBorrowGuard<u32> {
                        rsconnect::ReactiveBorrowGuard::new(&self.signal_items_sold)
                    }
                    pub(super) fn get_mut_item_cost_dollar(&self) -> rsconnect::ReactiveBorrowGuard<f32> {
                        rsconnect::ReactiveBorrowGuard::new(&self.signal_item_cost_dollar)
                    }
                    pub(super) fn get_mut_items_produced(&self) -> rsconnect::ReactiveBorrowGuard<u32> {
                        rsconnect::ReactiveBorrowGuard::new(&self.signal_items_produced)
                    }
                    pub(super) fn get_mut_name(&self) -> rsconnect::ReactiveBorrowGuard<Name> {
                        rsconnect::ReactiveBorrowGuard::new(&self.signal_name)
                    }
                    pub(super) fn get_mut_data(&self) -> rsconnect::ReactiveBorrowGuard<Data> {
                        rsconnect::ReactiveBorrowGuard::new(&self.signal_data)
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
                impl<Name: AsRef<str> + 'static, Data: BusinessData> rsconnect::ReactiveSource for Reactive<Name, Data> {
                    type Weak = ReactiveWeak<Name, Data>;
                    fn downgrade(&self) -> Self::Weak {
                        Reactive::downgrade(self)
                    }
                    fn from_weak(weak: &Self::Weak) -> Option<Self> {
                        ReactiveWeak::upgrade(weak)
                    }
                }
                impl<Name: AsRef<str> + 'static, Data: BusinessData> Into<Business<Name, Data>> for &Reactive<Name, Data> where
                    for<'__> <f32 as rsconnect::TypeIdentity<'__>>::This: Clone,
                    for<'__> <u32 as rsconnect::TypeIdentity<'__>>::This: Clone,
                    for<'__> <f32 as rsconnect::TypeIdentity<'__>>::This: Clone,
                    for<'__> <u32 as rsconnect::TypeIdentity<'__>>::This: Clone,
                    for<'__> <Name as rsconnect::TypeIdentity<'__>>::This: Clone,
                    for<'__> <Data as rsconnect::TypeIdentity<'__>>::This: Clone
                {
                    fn into(self) -> Business<Name, Data> {
                        Business {
                            item_price_dollar: self.get_item_price_dollar().clone(),
                            items_sold: self.get_items_sold().clone(),
                            item_cost_dollar: self.get_item_cost_dollar().clone(),
                            items_produced: self.get_items_produced().clone(),
                            name: self.get_name().clone(),
                            data: self.get_data().clone()
                        }
                    }
                }
                impl<Name: AsRef<str> + 'static, Data: BusinessData> rsconnect::InertSync<Business<Name, Data>> for Reactive<Name, Data> where
                    for<'__> <f32 as rsconnect::TypeIdentity<'__>>::This: Clone,
                    for<'__> <u32 as rsconnect::TypeIdentity<'__>>::This: Clone,
                    for<'__> <f32 as rsconnect::TypeIdentity<'__>>::This: Clone,
                    for<'__> <u32 as rsconnect::TypeIdentity<'__>>::This: Clone,
                    for<'__> <Name as rsconnect::TypeIdentity<'__>>::This: Clone,
                    for<'__> <Data as rsconnect::TypeIdentity<'__>>::This: Clone
                {
                    fn sync_from(&mut self, inert_object: &Business<Name, Data>) {
                        rsconnect::run_action(|| {
                            self.change_item_price_dollar(|value| *value = inert_object.item_price_dollar.clone());
                            self.change_items_sold(|value| *value = inert_object.items_sold.clone());
                            self.change_item_cost_dollar(|value| *value = inert_object.item_cost_dollar.clone());
                            self.change_items_produced(|value| *value = inert_object.items_produced.clone());
                            self.change_name(|value| *value = inert_object.name.clone());
                            self.change_data(|value| *value = inert_object.data.clone());
                        });
                    }
                    fn sync_to(&self, inert_object: &mut Business<Name, Data>) {
                        inert_object.item_price_dollar = self.get_item_price_dollar().clone();
                        inert_object.items_sold = self.get_items_sold().clone();
                        inert_object.item_cost_dollar = self.get_item_cost_dollar().clone();
                        inert_object.items_produced = self.get_items_produced().clone();
                        inert_object.name = self.get_name().clone();
                        inert_object.data = self.get_data().clone();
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
                    }
                }
                impl<Name: AsRef<str> + 'static, Data: BusinessData> rsconnect::AsBorrow for Reactive<Name, Data> {
                    type Borrow = ReactiveBorrow<Name, Data>;
                    fn as_borrow(inner: rsconnect::Signal<Self>) -> Self::Borrow {
                        ReactiveBorrow { inner }
                    }
                }
                pub struct ReactiveBorrow<Name: AsRef<str> + 'static, Data: BusinessData> {
                    inner: rsconnect::Signal<Reactive<Name, Data>>,
                }
                impl<Name: AsRef<str> + 'static, Data: BusinessData> rsconnect::ReactiveUnsafeInner<rsconnect::Signal<Reactive<Name, Data>>> for ReactiveBorrow<Name, Data> {
                    unsafe fn get_inner(&mut self) -> &mut rsconnect::Signal<Reactive<Name, Data>> {
                        &mut self.inner
                    }
                }
            }
            impl<Name: AsRef<str> + 'static, Data: BusinessData> business::Reactive<Name, Data> {
                pub fn new(init: Business<Name, Data>) -> Self {
                    let reactive = Self {
                        inner: std::rc::Rc::new(business::ReactiveData::new(init)),
                    };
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
                pub fn change_item_price_dollar<F: Fn(&mut f32) -> ()>(&mut self, change: F) -> &mut Self {
                    self.inner.change_item_price_dollar(change);
                    self
                }
                pub fn change_items_sold<F: Fn(&mut u32) -> ()>(&mut self, change: F) -> &mut Self {
                    self.inner.change_items_sold(change);
                    self
                }
                pub fn change_item_cost_dollar<F: Fn(&mut f32) -> ()>(&mut self, change: F) -> &mut Self {
                    self.inner.change_item_cost_dollar(change);
                    self
                }
                pub fn change_items_produced<F: Fn(&mut u32) -> ()>(&mut self, change: F) -> &mut Self {
                    self.inner.change_items_produced(change);
                    self
                }
                pub fn change_name<F: Fn(&mut Name) -> ()>(&mut self, change: F) -> &mut Self {
                    self.inner.change_name(change);
                    self
                }
                pub fn change_data<F: Fn(&mut Data) -> ()>(&mut self, change: F) -> &mut Self {
                    self.inner.change_data(change);
                    self
                }
                #[allow(dead_code)]
                pub fn get_mut_item_price_dollar(&self) -> rsconnect::ReactiveBorrowGuard<f32> {
                    self.inner.get_mut_item_price_dollar()
                }
                #[allow(dead_code)]
                pub fn get_mut_items_sold(&self) -> rsconnect::ReactiveBorrowGuard<u32> {
                    self.inner.get_mut_items_sold()
                }
                #[allow(dead_code)]
                pub fn get_mut_item_cost_dollar(&self) -> rsconnect::ReactiveBorrowGuard<f32> {
                    self.inner.get_mut_item_cost_dollar()
                }
                #[allow(dead_code)]
                pub fn get_mut_items_produced(&self) -> rsconnect::ReactiveBorrowGuard<u32> {
                    self.inner.get_mut_items_produced()
                }
                #[allow(dead_code)]
                pub fn get_mut_name(&self) -> rsconnect::ReactiveBorrowGuard<Name> {
                    self.inner.get_mut_name()
                }
                #[allow(dead_code)]
                pub fn get_mut_data(&self) -> rsconnect::ReactiveBorrowGuard<Data> {
                    self.inner.get_mut_data()
                }
                pub fn derived_business_derived(&self) -> &business_derived::Struct<Data::Address> {
                    self.inner
                        .derived_business_derived
                        .get()
                        .expect("derived memos initialized in Reactive::new")
                }
            }
            #[allow(dead_code)]
            impl<Name: AsRef<str> + 'static, Data: BusinessData> business::ReactiveBorrow<Name, Data> {
                pub fn change_item_price_dollar<F: Fn(&mut f32) -> ()>(&mut self, change: F) -> &mut Self {
                    rsconnect::change_reactive_inner_field!(self, change_item_price_dollar, change);
                    self
                }
                pub fn change_items_sold<F: Fn(&mut u32) -> ()>(&mut self, change: F) -> &mut Self {
                    rsconnect::change_reactive_inner_field!(self, change_items_sold, change);
                    self
                }
                pub fn change_item_cost_dollar<F: Fn(&mut f32) -> ()>(&mut self, change: F) -> &mut Self {
                    rsconnect::change_reactive_inner_field!(self, change_item_cost_dollar, change);
                    self
                }
                pub fn change_items_produced<F: Fn(&mut u32) -> ()>(&mut self, change: F) -> &mut Self {
                    rsconnect::change_reactive_inner_field!(self, change_items_produced, change);
                    self
                }
                pub fn change_name<F: Fn(&mut Name) -> ()>(&mut self, change: F) -> &mut Self {
                    rsconnect::change_reactive_inner_field!(self, change_name, change);
                    self
                }
                pub fn change_data<F: Fn(&mut Data) -> ()>(&mut self, change: F) -> &mut Self {
                    rsconnect::change_reactive_inner_field!(self, change_data, change);
                    self
                }
            }
        }
        .to_string();

        assert_eq!(canonical_items(&result), canonical_items(&expected));
    }

    #[test]
    fn reactive_struct_with_where_clause_merges_predicates_into_clone_impl() {
        let attr = ReactiveAttr {
            module_name: parse_quote!(sealed_doc),
            derived_paths: vec![],
        };

        let doc_struct: ItemStruct = parse_quote! {
            pub struct SealedDoc<T>
            where
                T: Seal + 'static
            {
                title: String,
                seal: T,
            }
        };

        let result = reactive(attr, doc_struct).unwrap().to_string();

        // The generated `Into<SealedDoc<T>> for &Reactive<T>` impl merges the
        // struct's own where-clause predicate with one Clone bound per field.
        let expected_source = quote! {
            impl<T> Into<SealedDoc<T>> for &Reactive<T>
            where
                T: Seal + 'static,
                for<'__> <String as rsconnect::TypeIdentity<'__>>::This: Clone,
                for<'__> <T as rsconnect::TypeIdentity<'__>>::This: Clone
            {
                fn into(self) -> SealedDoc<T> {
                    SealedDoc {
                        title: self.get_title().clone(),
                        seal: self.get_seal().clone()
                    }
                }
            }
        }
        .to_string();
        let expected_into_impl = canonical_items(&expected_source);

        let parsed = syn::parse_file(&result).expect("generated output is valid Rust");
        let module = parsed
            .items
            .iter()
            .find_map(|item| match item {
                syn::Item::Mod(item_mod) if item_mod.ident == "sealed_doc" => Some(item_mod),
                _ => None,
            })
            .expect("generated module named sealed_doc");
        let (_, module_items_src) = module.content.as_ref().expect("inline module");
        let module_items: Vec<String> = module_items_src
            .iter()
            .map(|item| item.to_token_stream().to_string())
            .collect();

        assert!(
            module_items.contains(&expected_into_impl[0]),
            "generated module is missing the merged-where-clause Into impl"
        );
    }
}
