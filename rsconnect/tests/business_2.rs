use rsconnect::run_action;
use rsconnect_macros::{reactive, reactive_derived};

#[reactive(business, business_derived)]
struct Business {
    sales: business_sales::Reactive,
    production: business_production::Reactive,
}

#[reactive(business_sales, business_sales_derived)]
struct BusinessSales {
    item_price_dollar: f32,
    items_sold: u32,
}

#[reactive(business_production, business_production_derived)]
struct BusinessProduction {
    item_cost_dollar: f32,
    items_produced: u32,
}

#[reactive_derived(business_sales_derived, business_sales)]
trait BusinessSalesDerived {
    fn total_revenue_dollar(&self) -> f32 {
        (*self.get_items_sold() as f32) * *self.get_item_price_dollar()
    }
}

#[reactive_derived(business_production_derived, business_production)]
trait BusinessProductionDerived {
    fn total_cost_dollar(&self) -> f32 {
        (*self.get_items_produced() as f32) * *self.get_item_cost_dollar()
    }
}

#[reactive_derived(business_derived, business)]
trait BusinessDerived {
    fn profit_dollar(&self) -> f32 {
        *self.get_sales().get_total_revenue_dollar()
            - *self.get_production().get_total_cost_dollar()
    }
    fn tax(&self) -> f32 {
        *self.get_profit_dollar() * 0.3
    }
}

#[test]
fn business() {
    let mut b = business::Reactive::new(Business {
        sales: business_sales::Reactive::new(BusinessSales {
            item_price_dollar: 20.0,
            items_sold: 6,
        }),
        production: business_production::Reactive::new(BusinessProduction {
            item_cost_dollar: 10.0,
            items_produced: 10,
        }),
    });

    assert_eq!(*b.get_profit_dollar(), 20.0);
    assert_eq!(*b.get_production().get_total_cost_dollar(), 100.0);
    assert_eq!(*b.get_sales().get_total_revenue_dollar(), 120.0);
    // Nested field access (not derived): the parent exposes the children's
    // reactives through field getters; the children's own field getters
    // compose on top of them.
    assert_eq!(*b.get_sales().get_item_price_dollar(), 20.0);
    assert_eq!(*b.get_production().get_items_produced(), 10);
    assert_eq!(*b.get_tax(), 6.0);

    // Nested mutations run inside an action: effects observe consistent
    // state and flush once, even though the inner change_* mutates fields
    // while the outer change_* is in progress.
    run_action(|| {
        b.change_sales(|business_sales| {
            business_sales.change_item_price_dollar(|val| *val = 30.0);
        });
    });

    assert_eq!(*b.get_production().get_total_cost_dollar(), 100.0);
    assert_eq!(*b.get_sales().get_total_revenue_dollar(), 180.0);
    assert_eq!(*b.get_profit_dollar(), 80.0);
    assert_eq!(*b.get_tax(), 24.0);

    run_action(|| {
        b.change_production(|business_production| {
            business_production.change_item_cost_dollar(|val| *val = 15.0);
        });
    });

    assert_eq!(*b.get_sales().get_total_revenue_dollar(), 180.0);
    assert_eq!(*b.get_production().get_total_cost_dollar(), 150.0);
    assert_eq!(*b.get_profit_dollar(), 30.0);
    assert_eq!(*b.get_tax(), 9.0);

    let mut b = Box::new(b);

    assert_eq!(*b.get_profit_dollar(), 30.0);
    assert_eq!(*b.get_production().get_total_cost_dollar(), 150.0);
    assert_eq!(*b.get_sales().get_total_revenue_dollar(), 180.0);
    assert_eq!(*b.get_tax(), 9.0);

    run_action(|| {
        b.change_sales(|business_sales| {
            business_sales.change_items_sold(|val| *val = 7);
        });
    });

    assert_eq!(*b.get_production().get_total_cost_dollar(), 150.0);
    assert_eq!(*b.get_sales().get_total_revenue_dollar(), 210.0);
    assert_eq!(*b.get_profit_dollar(), 60.0);
    assert_eq!(*b.get_tax(), 18.0);

    run_action(|| {
        b.change_production(|business_production| {
            business_production.change_items_produced(|val| *val = 11);
        });
    });

    assert_eq!(*b.get_sales().get_total_revenue_dollar(), 210.0);
    assert_eq!(*b.get_production().get_total_cost_dollar(), 165.0);
    assert_eq!(*b.get_profit_dollar(), 45.0);
    assert_eq!(*b.get_tax(), 13.500001);
}
