//! Compile-and-output verification for every example in the workspace
//! README.md and llm-reference.md. If an example here breaks, the docs are
//! stale.

mod ex_visionary {
    use rsconnect::{effect, run_action};
    use rsconnect_macros::{reactive, reactive_derived};

    #[reactive(visionary, visionary_derived)]
    struct Visionary {
        name: String,
        last_name: String,
    }

    #[reactive_derived(visionary_derived, visionary)]
    trait VisionaryDerived {
        fn full_name(&self) -> String {
            format!("{} {}", *self.get_name(), *self.get_last_name())
        }
    }

    #[test]
    fn intro_and_effect() {
        let mut visionary = visionary::Reactive::new(Visionary {
            name: "Ada".to_string(),
            last_name: "Lovelace".to_string(),
        });

        assert_eq!(*visionary.get_full_name(), "Ada Lovelace");

        effect({
            let visionary = visionary.clone();
            move || println!("{} was a visionary", *visionary.get_full_name())
        });

        run_action(|| {
            visionary.change_name(|name| *name = "Luis".to_string());
            visionary.change_last_name(|last_name| *last_name = "Alvarez".to_string());
        });

        assert_eq!(*visionary.get_full_name(), "Luis Alvarez");
    }
}

mod ex_person {
    use rsconnect::effect;
    use rsconnect_macros::{reactive, reactive_derived};
    use std::{cell::RefCell, rc::Rc};

    #[reactive(person, person_derived)]
    struct Person {
        name: String,
        children: Vec<String>,
        grandchildren: Vec<String>,
    }

    #[reactive_derived(person_derived, person)]
    trait PersonDerived {
        fn descendants_count(&self) -> usize {
            self.get_children().len() + self.get_grandchildren().len()
        }
    }

    #[test]
    fn descendants() {
        let mut person = person::Reactive::new(Person {
            name: "Nicola Geiger".to_string(),
            children: vec!["Andrea Geiger".to_string(), "Vanessa Fabrega".to_string()],
            grandchildren: vec![],
        });

        let log = Rc::new(RefCell::new(Vec::new()));
        effect({
            let person = person.clone();
            let log = log.clone();
            move || {
                log.borrow_mut().push(format!(
                    "{} has {} descendants",
                    *person.get_name(),
                    *person.get_descendants_count()
                ));
            }
        });
        assert_eq!(
            *log.borrow(),
            vec!["Nicola Geiger has 2 descendants".to_string()]
        );

        person.change_grandchildren(|grandchildren| {
            grandchildren.push("Alexa Fabrega-Geiger".to_string());
        });
        assert_eq!(
            *log.borrow(),
            vec![
                "Nicola Geiger has 2 descendants".to_string(),
                "Nicola Geiger has 3 descendants".to_string()
            ]
        );
    }
}

mod ex_business {
    use rsconnect::effect;
    use rsconnect_macros::{reactive, reactive_derived};
    use std::{cell::RefCell, rc::Rc};

    #[reactive(business, business_derived)]
    struct Business {
        item_price_dollar: f32,
        items_sold: u32,
        item_cost_dollar: f32,
        items_produced: u32,
    }

    #[reactive_derived(business_derived, business)]
    trait BusinessDerived {
        fn total_revenue_dollar(&self) -> f32 {
            (*self.get_items_sold() as f32) * *self.get_item_price_dollar()
        }

        fn total_cost_dollar(&self) -> f32 {
            (*self.get_items_produced() as f32) * *self.get_item_cost_dollar()
        }

        fn profit_dollar(&self) -> f32 {
            *self.get_total_revenue_dollar() - *self.get_total_cost_dollar()
        }
    }

    #[test]
    fn revenue_cost_profit() {
        let mut business = business::Reactive::new(Business {
            item_price_dollar: 20.0,
            items_sold: 6,
            item_cost_dollar: 10.0,
            items_produced: 10,
        });

        let log = Rc::new(RefCell::new(Vec::new()));
        effect({
            let business = business.clone();
            let log = log.clone();
            move || {
                log.borrow_mut().push(format!(
                    "revenue {}, cost {}, profit {}",
                    *business.get_total_revenue_dollar(),
                    *business.get_total_cost_dollar(),
                    *business.get_profit_dollar()
                ));
            }
        });
        assert_eq!(
            *log.borrow(),
            vec!["revenue 120, cost 100, profit 20".to_string()]
        );

        business.change_item_price_dollar(|price| *price = 30.0);
        assert_eq!(
            *log.borrow(),
            vec![
                "revenue 120, cost 100, profit 20".to_string(),
                "revenue 180, cost 100, profit 80".to_string()
            ]
        );
    }
}

mod ex_nested_business {
    use rsconnect::{effect, run_action};
    use rsconnect_macros::{reactive, reactive_derived};
    use std::{cell::RefCell, rc::Rc};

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
    }

    #[test]
    fn nested_profit() {
        let mut business = business::Reactive::new(Business {
            sales: business_sales::Reactive::new(BusinessSales {
                item_price_dollar: 20.0,
                items_sold: 6,
            }),
            production: business_production::Reactive::new(BusinessProduction {
                item_cost_dollar: 10.0,
                items_produced: 10,
            }),
        });

        let log = Rc::new(RefCell::new(Vec::new()));
        effect({
            let business = business.clone();
            let log = log.clone();
            move || {
                log.borrow_mut()
                    .push(format!("profit {}", *business.get_profit_dollar()));
            }
        });
        assert_eq!(*log.borrow(), vec!["profit 20".to_string()]);

        run_action(|| {
            business.change_sales(|sales| {
                sales.change_item_price_dollar(|price| *price = 30.0);
            });
        });
        assert_eq!(
            *log.borrow(),
            vec!["profit 20".to_string(), "profit 80".to_string()]
        );
    }
}

mod ex_item {
    use rsconnect::effect;
    use rsconnect_macros::{reactive, reactive_derived};
    use std::{cell::RefCell, rc::Rc};

    #[reactive(item, item_derived)]
    struct Item {
        a: i32,
        b: i32,
    }

    #[reactive_derived(item_derived, item)]
    trait ItemDerived {
        fn c(&self) -> i32 {
            *self.get_a() + *self.get_b()
        }
    }

    #[test]
    fn effect_and_dispose() {
        let mut item = item::Reactive::new(Item { a: 100, b: 200 });

        let log = Rc::new(RefCell::new(Vec::new()));
        let handle = effect({
            let item = item.clone();
            let log = log.clone();
            move || log.borrow_mut().push(*item.get_c())
        });
        assert_eq!(*log.borrow(), vec![300]);

        item.change_a(|a| *a = 200);
        assert_eq!(*log.borrow(), vec![300, 400]);

        handle.dispose();

        item.change_a(|a| *a = 300);
        assert_eq!(*log.borrow(), vec![300, 400]);
    }
}

mod ex_effect_cleanup {
    use rsconnect::{effect, on_cleanup, signal};
    use std::{cell::RefCell, rc::Rc};

    #[test]
    fn setup_cleanup_sessions() {
        let a = signal(100);
        let log = Rc::new(RefCell::new(Vec::new()));

        let handle = effect({
            let log = log.clone();
            move || {
                let value = a.get();
                log.borrow_mut().push(format!("setup {}", value));
                on_cleanup({
                    let log = log.clone();
                    move || log.borrow_mut().push(format!("cleanup {}", value))
                });
            }
        });
        assert_eq!(*log.borrow(), vec!["setup 100".to_string()]);

        a.set(200);
        assert_eq!(
            *log.borrow(),
            vec![
                "setup 100".to_string(),
                "cleanup 100".to_string(),
                "setup 200".to_string()
            ]
        );

        handle.dispose();
        assert_eq!(
            *log.borrow(),
            vec![
                "setup 100".to_string(),
                "cleanup 100".to_string(),
                "setup 200".to_string(),
                "cleanup 200".to_string()
            ]
        );
    }
}

mod ex_scope {
    use rsconnect::{count, on_cleanup, scope, signal};
    use std::{cell::RefCell, rc::Rc};

    #[test]
    fn baseline_restored() {
        let baseline = count();
        let log = Rc::new(RefCell::new(Vec::new()));

        let handle = scope({
            let log = log.clone();
            move || {
                let _secret = signal(42);
                on_cleanup(move || log.borrow_mut().push("scope cleaned up".to_string()));
            }
        });
        assert!(log.borrow().is_empty());

        handle.dispose();
        assert_eq!(*log.borrow(), vec!["scope cleaned up".to_string()]);
        assert_eq!(count(), baseline);
    }
}

mod ex_reactive_setup {
    use rsconnect::{ReactiveSetup, count, effect};
    use rsconnect_macros::{reactive, reactive_derived};

    #[reactive(counter, counter_derived)]
    struct Counter {
        count: i32,
    }

    #[reactive_derived(counter_derived, counter)]
    trait CounterDerived {
        fn doubled(&self) -> i32 {
            *self.get_count() * 2
        }
    }

    #[test]
    fn reactive_setup() {
        let baseline = count();
        let setup = ReactiveSetup::new(|| counter::Reactive::new(Counter { count: 0 }));
        let (mut counter, scope) = setup.mount();

        effect({
            let counter = counter.clone();
            move || println!("doubled: {}", *counter.get_doubled())
        });

        assert!(count().0 > baseline.0, "the mounted graph grew");

        counter.change_count(|count| *count += 21);
        assert_eq!(*counter.get_doubled(), 42);

        let during = count();
        scope.dispose();
        assert!(
            count().0 < during.0,
            "the mount scope took its nodes with it"
        );
    }
}

mod ex_context {
    use rsconnect::{provide_context, scope, use_context};

    #[test]
    fn typed_di() {
        scope(|| {
            provide_context(7i32);

            scope(|| {
                assert_eq!(use_context::<i32>(), Some(7));
            });
        });

        assert_eq!(use_context::<i32>(), None);
    }
}

mod ex_resource {
    use rsconnect::{resource, signal};

    #[test]
    fn refetch_on_dependency_change() {
        let user_id = signal(1);

        // A spawner that runs each fetch to completion inline.
        let user = resource(futures::executor::block_on, move || {
            let id = user_id.get();
            async move { format!("user{id}") }
        });

        assert_eq!(user.value.get(), Some("user1".to_string()));

        user_id.set(2); // triggers a refetch
        assert_eq!(user.value.get(), Some("user2".to_string()));
    }
}

mod ex_nolan {
    use rsconnect::{effect, signal};
    use std::{cell::RefCell, rc::Rc};

    #[test]
    fn collection_updates() {
        let nolan_films = signal(vec!["Interstellar", "Inception", "The Dark Knight"]);
        let log = Rc::new(RefCell::new(Vec::new()));

        effect({
            let log = log.clone();
            move || {
                log.borrow_mut()
                    .push(format!("We have {} Nolan films", nolan_films.read().len()));
            }
        });
        assert_eq!(*log.borrow(), vec!["We have 3 Nolan films".to_string()]);

        nolan_films.update(|films| films.push("Tenet"));
        assert_eq!(
            *log.borrow(),
            vec![
                "We have 3 Nolan films".to_string(),
                "We have 4 Nolan films".to_string()
            ]
        );
    }
}

mod ex_family_tax {
    use rsconnect::{effect, memo, signal};
    use std::{cell::RefCell, rc::Rc};

    #[test]
    fn dynamic_dependencies() {
        let mother = signal(55_000);
        let father = signal(34_000);
        let son = signal(15_000);
        let taxable = signal(true);

        let log = Rc::new(RefCell::new(Vec::new()));

        let total_tax = memo({
            let log = log.clone();
            move || {
                log.borrow_mut().push("Calculating total tax".to_string());
                if taxable.get() {
                    mother.get() / 5 + father.get() / 10 + son.get() / 20
                } else {
                    0
                }
            }
        });

        effect({
            let log = log.clone();
            move || {
                let value = total_tax.get(); // the memo logs while this runs
                log.borrow_mut()
                    .push(format!("Total family tax: {}", value));
            }
        });
        assert_eq!(
            *log.borrow(),
            vec![
                "Calculating total tax".to_string(),
                "Total family tax: 15150".to_string()
            ]
        );

        mother.set(65_000);
        assert_eq!(
            *log.borrow(),
            vec![
                "Calculating total tax".to_string(),
                "Total family tax: 15150".to_string(),
                "Calculating total tax".to_string(),
                "Total family tax: 17150".to_string()
            ]
        );

        taxable.set(false);
        assert_eq!(
            *log.borrow(),
            vec![
                "Calculating total tax".to_string(),
                "Total family tax: 15150".to_string(),
                "Calculating total tax".to_string(),
                "Total family tax: 17150".to_string(),
                "Calculating total tax".to_string(),
                "Total family tax: 0".to_string()
            ]
        );

        mother.set(75_000);
        assert_eq!(log.borrow().len(), 6); // nothing new: dependency dropped
    }
}

mod ex_untrack {
    use rsconnect::{effect, signal, untrack};
    use std::{cell::RefCell, rc::Rc};

    #[test]
    fn untracked_read_does_not_subscribe() {
        let first_name = signal("John");
        let last_name = signal("Smith");
        let log = Rc::new(RefCell::new(Vec::new()));

        effect({
            let log = log.clone();
            move || {
                let first = untrack(|| first_name.get());
                log.borrow_mut()
                    .push(format!("{} {}", first, last_name.get()));
            }
        });
        assert_eq!(*log.borrow(), vec!["John Smith".to_string()]);

        first_name.set("Kevin");
        assert_eq!(*log.borrow(), vec!["John Smith".to_string()]);

        last_name.set("Doe");
        assert_eq!(
            *log.borrow(),
            vec!["John Smith".to_string(), "Kevin Doe".to_string()]
        );
    }
}

// The complete example from llm-reference.md, verbatim.
mod ex_complete_example {
    use rsconnect::{effect, run_action};
    use rsconnect_macros::{reactive, reactive_derived};

    #[reactive(business, business_derived)]
    struct Business {
        item_price_dollar: f32,
        items_sold: u32,
        item_cost_dollar: f32,
        items_produced: u32,
    }

    #[reactive_derived(business_derived, business)]
    trait BusinessDerived {
        fn total_revenue_dollar(&self) -> f32 {
            (*self.get_items_sold() as f32) * *self.get_item_price_dollar()
        }
        fn total_cost_dollar(&self) -> f32 {
            (*self.get_items_produced() as f32) * *self.get_item_cost_dollar()
        }
        fn profit_dollar(&self) -> f32 {
            *self.get_total_revenue_dollar() - *self.get_total_cost_dollar()
        }
    }

    #[test]
    fn complete_example() {
        let mut b = business::Reactive::new(Business {
            item_price_dollar: 20.0,
            items_sold: 6,
            item_cost_dollar: 10.0,
            items_produced: 10,
        });
        assert_eq!(*b.get_profit_dollar(), 20.0); // 120 revenue - 100 cost

        let handle = effect({
            let b = b.clone();
            move || println!("{}", *b.get_profit_dollar())
        });
        // runs immediately: prints 20

        run_action(|| {
            b.change_item_price_dollar(|p| *p = 30.0);
            b.change_items_sold(|s| *s = 7);
        });
        // effect re-runs once: 210 - 100 = 110

        handle.dispose();
        drop(b); // disposes the object's scope; graph returns to baseline
    }
}

// The shared-derived-trait example from the README's
// "Derived traits compose" section, verbatim.
mod ex_shared_payroll {
    use rsconnect_macros::{reactive, reactive_derived};

    #[reactive(employee, employee_derived, payroll_derived)]
    struct Employee {
        hourly_rate_dollar: f32,
        hours_worked: u32,
    }

    #[reactive(contractor, contractor_derived, payroll_derived)]
    struct Contractor {
        project_fee_dollar: f32,
        projects_delivered: usize,
    }

    #[reactive_derived(employee_derived, employee)]
    trait EmployeeDerived {
        fn gross_pay_dollar(&self) -> f32 {
            *self.get_hourly_rate_dollar() * (*self.get_hours_worked() as f32)
        }
    }

    #[reactive_derived(contractor_derived, contractor)]
    trait ContractorDerived {
        fn gross_pay_dollar(&self) -> f32 {
            *self.get_project_fee_dollar() * (*self.get_projects_delivered() as f32)
        }
    }

    #[reactive_derived(payroll_derived, employee, contractor)]
    trait PayrollDerived {
        fn net_pay_dollar(&self) -> f32 {
            let gross = *self.get_gross_pay_dollar();
            gross - gross / 4.0
        }
    }

    #[test]
    fn shared_payroll_rule() {
        let mut employee = employee::Reactive::new(Employee {
            hourly_rate_dollar: 30.0,
            hours_worked: 40,
        });
        let contractor = contractor::Reactive::new(Contractor {
            project_fee_dollar: 250.0,
            projects_delivered: 4,
        });

        assert_eq!(*employee.get_net_pay_dollar(), 900.0); // gross 1200, minus a quarter
        assert_eq!(*contractor.get_net_pay_dollar(), 750.0); // gross 1000

        employee.change_hours_worked(|hours| *hours = 45);

        assert_eq!(*employee.get_net_pay_dollar(), 1012.5); // gross 1350
        assert_eq!(*contractor.get_net_pay_dollar(), 750.0); // untouched
    }
}

mod ex_report_sync {
    use rsconnect::InertSync;
    use rsconnect_macros::reactive;

    #[reactive(report)]
    struct Report {
        title: String,
        pages: u32,
    }

    #[test]
    fn sync_with_an_inert_struct() {
        let mut report = report::Reactive::new(Report {
            title: "Q3 Results".to_string(),
            pages: 12,
        });

        // An inert struct edited outside the graph...
        let mut draft = Report {
            title: "Q3 Results (final)".to_string(),
            pages: 14,
        };

        report.sync_from(&draft);
        assert_eq!(*report.get_title(), "Q3 Results (final)");
        assert_eq!(*report.get_pages(), 14);

        // ...and back out again after further changes inside the graph.
        report.change_pages(|pages| *pages = 16);
        report.sync_to(&mut draft);
        assert_eq!(draft.pages, 16);
    }
}

mod ex_report_observe {
    use rsconnect::{Observe, effect};
    use rsconnect_macros::reactive;

    #[reactive(report)]
    struct Report {
        title: String,
        pages: u32,
    }

    #[test]
    fn observe_every_field() {
        let mut report = report::Reactive::new(Report {
            title: "Q3 Results".to_string(),
            pages: 12,
        });

        let changes = std::rc::Rc::new(std::cell::Cell::new(0));
        let handle = effect({
            let report = report.clone();
            let changes = changes.clone();
            move || {
                report.observe_all(); // subscribe to every field; no value read here
                changes.set(changes.get() + 1);
            }
        });
        assert_eq!(changes.get(), 1);

        report.change_pages(|pages| *pages = 14);
        assert_eq!(changes.get(), 2);

        report.change_title(|title| *title = "Q3 Final".to_string());
        assert_eq!(changes.get(), 3);

        handle.dispose();
        drop(report);
    }
}
