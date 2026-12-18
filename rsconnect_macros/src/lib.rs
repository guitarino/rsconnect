use proc_macro::TokenStream;
use syn::{Error, ItemStruct, ItemTrait, parse_macro_input};

mod attr_reactive;
mod attr_reactive_derived;
mod reactive;
mod reactive_derived;

#[proc_macro_attribute]
pub fn reactive(attr: TokenStream, item: TokenStream) -> TokenStream {
    let attr_reactive = parse_macro_input!(attr as attr_reactive::ReactiveAttr);
    let item_struct = parse_macro_input!(item as ItemStruct);

    reactive::reactive(attr_reactive, item_struct)
        .unwrap_or_else(Error::into_compile_error)
        .into()
}

#[proc_macro_attribute]
pub fn reactive_derived(attr: TokenStream, item: TokenStream) -> TokenStream {
    let attr_reactive_derived =
        parse_macro_input!(attr as attr_reactive_derived::ReactiveDerivedAttr);
    let item_trait = parse_macro_input!(item as ItemTrait);

    reactive_derived::reactive_derived(attr_reactive_derived, item_trait)
        .unwrap_or_else(Error::into_compile_error)
        .into()
}
