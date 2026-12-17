use crate::attr_reactive::ReactiveAttr;
use proc_macro2::TokenStream;
use quote::{format_ident, quote};
use syn::{
    Error, Field, FieldValue, ImplItemFn, ItemStruct, Result, parse_quote, spanned::Spanned,
};

pub(crate) fn reactive(attr: ReactiveAttr, item_struct: ItemStruct) -> Result<TokenStream> {
    let struct_name = &item_struct.ident;
    let visibility = &item_struct.vis;
    let module_name = &attr.module_name;
    let struct_generics = &item_struct.generics;
    let struct_attributes = &item_struct.attrs;
    let (_, passed_generics, where_clause) = item_struct.generics.split_for_impl();

    let mut signal_fields: Vec<Field> = vec![];
    let mut init_signal_fields: Vec<FieldValue> = vec![];
    let mut reactive_data_get_methods: Vec<ImplItemFn> = vec![];
    let mut reactive_data_change_methods: Vec<ImplItemFn> = vec![];
    let mut wrapper_get_methods: Vec<ImplItemFn> = vec![];
    let mut wrapper_change_methods: Vec<ImplItemFn> = vec![];

    for field in &item_struct.fields {
        let struct_ident = field
            .ident
            .clone()
            .ok_or_else(|| Error::new(item_struct.span(), "Struct fields must have names"))?;
        let signal_ident = format_ident!("signal_{}", struct_ident);
        let get_method_ident = format_ident!("get_{}", struct_ident);
        let change_method_ident = format_ident!("change_{}", struct_ident);
        let ty = &field.ty;
        let field_visibility = &field.vis;

        signal_fields.push(parse_quote! {
            #signal_ident: rsconnect::Signal<#ty>
        });
        init_signal_fields.push(parse_quote! {
            #signal_ident: rsconnect::signal(init.#struct_ident)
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
        wrapper_get_methods.push(parse_quote! {
            #field_visibility fn #get_method_ident(&self) -> rsconnect::SignalReadGuard<'_, #ty> {
                self.inner.#get_method_ident()
            }
        });
        wrapper_change_methods.push(parse_quote! {
            #field_visibility fn #change_method_ident<F: Fn(&mut #ty) -> ()>(&mut self, change: F) {
                self.inner.#change_method_ident(change)
            }
        });
    }

    let mut derived_fields: Vec<Field> = vec![];
    let mut init_derived_fields: Vec<FieldValue> = vec![];
    let mut two_phase_steps: Vec<TokenStream> = vec![];
    let mut accessors: Vec<ImplItemFn> = vec![];

    for (path, generics) in &attr.derived_paths {
        let last_segment_ident = path
            .segments
            .last()
            .ok_or_else(|| Error::new(path.span(), "Unexpectedly missing path segment"))?
            .ident
            .clone();
        let derived_ident = format_ident!("derived_{}", last_segment_ident);

        derived_fields.push(parse_quote! {
            pub(super) #derived_ident: std::cell::OnceCell<#path::Struct #generics>
        });
        init_derived_fields.push(parse_quote! {
            #derived_ident: std::cell::OnceCell::new()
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

    Ok(quote! {
        #item_struct
        #visibility mod #module_name {
            use super::*;
            #(#struct_attributes)*
            pub(super) struct ReactiveData #struct_generics #where_clause {
                #(#signal_fields,)*
                #(#derived_fields,)*
            }
            #(#struct_attributes)*
            impl #struct_generics ReactiveData #passed_generics #where_clause {
                pub(super) fn new(init: #struct_name #passed_generics) -> Self {
                    Self {
                        #(#init_signal_fields,)*
                        #(#init_derived_fields,)*
                    }
                }
                #(#reactive_data_get_methods)*
                #(#reactive_data_change_methods)*
            }
            #(#struct_attributes)*
            pub struct Reactive #struct_generics #where_clause {
                pub(super) inner: std::rc::Rc<ReactiveData #passed_generics>,
            }
        }
        impl #struct_generics Clone for #module_name::Reactive #passed_generics #where_clause {
            fn clone(&self) -> Self {
                Self {
                    inner: std::rc::Rc::clone(&self.inner),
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
            #(#accessors)*
        }
    })
}

#[cfg(test)]
mod reactive_macro_tests {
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
                }
                pub struct Reactive<Name: AsRef<str> + 'static, Data: BusinessData> {
                    pub(super) inner: std::rc::Rc<ReactiveData<Name, Data>>,
                }
            }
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
                pub fn change_item_price_dollar<F: Fn(&mut f32) -> ()>(&mut self, change: F) {
                    self.inner.change_item_price_dollar(change)
                }
                pub fn change_items_sold<F: Fn(&mut u32) -> ()>(&mut self, change: F) {
                    self.inner.change_items_sold(change)
                }
                pub fn change_item_cost_dollar<F: Fn(&mut f32) -> ()>(&mut self, change: F) {
                    self.inner.change_item_cost_dollar(change)
                }
                pub fn change_items_produced<F: Fn(&mut u32) -> ()>(&mut self, change: F) {
                    self.inner.change_items_produced(change)
                }
                pub fn change_name<F: Fn(&mut Name) -> ()>(&mut self, change: F) {
                    self.inner.change_name(change)
                }
                pub fn change_data<F: Fn(&mut Data) -> ()>(&mut self, change: F) {
                    self.inner.change_data(change)
                }
                pub fn derived_business_derived(&self) -> &business_derived::Struct<Data::Address> {
                    self.inner
                        .derived_business_derived
                        .get()
                        .expect("derived memos initialized in Reactive::new")
                }
            }
        }
        .to_string();

        assert_eq!(canonical_items(&result), canonical_items(&expected));
    }
}
