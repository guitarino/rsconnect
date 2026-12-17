// use rsconnect::{reactive, reactive_derived};

// #[reactive(business, business_production, business_sales, business_derived)]
// struct Business {
//     item_price_dollar: f32,
//     items_sold: u32,
//     item_cost_dollar: f32,
//     items_produced: u32,
// }

// #[reactive_derived(business_production, business)]
// trait BusinessProduction {
//     fn total_revenue_dollar(&self) -> f32 {
//         (*self.get_items_sold() as f32) * *self.get_item_price_dollar()
//     }
// }

// #[reactive_derived(business_sales, business)]
// trait BusinessSales {
//     fn total_cost_dollar(&self) -> f32 {
//         (*self.get_items_produced() as f32) * *self.get_item_cost_dollar()
//     }
// }

// #[reactive_derived(business_derived, business)]
// trait BusinessDerived {
//     fn profit_dollar(&self) -> f32 {
//         *self.get_total_revenue_dollar() - *self.get_total_cost_dollar()
//     }
//     fn tax(&self) -> f32 {
//         *self.get_profit_dollar() * 0.3
//     }
// }

// #[test]
// fn business() {
//     let mut b = business::Reactive::new(Business {
//         item_cost_dollar: 10.0,
//         item_price_dollar: 20.0,
//         items_produced: 10,
//         items_sold: 6,
//     });

//     assert_eq!(*b.get_profit_dollar(), 20.0);
//     assert_eq!(*b.get_total_cost_dollar(), 100.0);
//     assert_eq!(*b.get_total_revenue_dollar(), 120.0);
//     assert_eq!(*b.get_tax(), 6.0);

//     b.change_item_price_dollar(|val| *val = 30.0);

//     assert_eq!(*b.get_total_cost_dollar(), 100.0);
//     assert_eq!(*b.get_total_revenue_dollar(), 180.0);
//     assert_eq!(*b.get_profit_dollar(), 80.0);
//     assert_eq!(*b.get_tax(), 24.0);

//     b.change_item_cost_dollar(|val| *val = 15.0);

//     assert_eq!(*b.get_total_revenue_dollar(), 180.0);
//     assert_eq!(*b.get_total_cost_dollar(), 150.0);
//     assert_eq!(*b.get_profit_dollar(), 30.0);
//     assert_eq!(*b.get_tax(), 9.0);

//     let mut b = Box::new(b);

//     assert_eq!(*b.get_profit_dollar(), 30.0);
//     assert_eq!(*b.get_total_cost_dollar(), 150.0);
//     assert_eq!(*b.get_total_revenue_dollar(), 180.0);
//     assert_eq!(*b.get_tax(), 9.0);

//     b.change_items_sold(|val| *val = 7);

//     assert_eq!(*b.get_total_cost_dollar(), 150.0);
//     assert_eq!(*b.get_total_revenue_dollar(), 210.0);
//     assert_eq!(*b.get_profit_dollar(), 60.0);
//     assert_eq!(*b.get_tax(), 18.0);

//     b.change_items_produced(|val| *val = 11);

//     assert_eq!(*b.get_total_revenue_dollar(), 210.0);
//     assert_eq!(*b.get_total_cost_dollar(), 165.0);
//     assert_eq!(*b.get_profit_dollar(), 45.0);
//     assert_eq!(*b.get_tax(), 13.500001);
// }
