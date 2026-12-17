use crate::attr_reactive::ReactiveAttr;
use proc_macro2::{Span, TokenStream};
use syn::{Error, ItemStruct, Result};

pub(crate) fn reactive(_attr: ReactiveAttr, _item: ItemStruct) -> Result<TokenStream> {
    Err(Error::new(
        Span::call_site(),
        "reactive generator not implemented",
    ))
}

#[cfg(test)]
mod reactive_macro_tests {
    use super::*;
    use pretty_assertions::assert_eq;
    use quote::quote;
    use syn::parse_quote;

    #[test]
    #[ignore]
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

        assert_eq!(result, expected);
    }
}
