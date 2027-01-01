# rsconnect

`rsconnect` brings **fine-grained, signals-based reactive state** to Rust. The workspace ships these crates: `rsconnect`, a wrapper around the [samara signals](https://github.com/wuzekang/samara); `rsconnect_macros`, the attribute macros that turn plain structs and traits into reactive structures; and bindings for [GPUI](https://github.com/zed-industries/gpui), [Freya](https://github.com/freya-rs/freya), and [Floem](https://github.com/lapce/floem): [`rsconnect_gpui`](https://github.com/guitarino/rsconnect/tree/main/rsconnect_gpui/README.md), [`rsconnect_freya`](https://github.com/guitarino/rsconnect/tree/main/rsconnect_freya/README.md), and [`rsconnect_floem`](https://github.com/guitarino/rsconnect/tree/main/rsconnect_floem/README.md).

```rust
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

let visionary = visionary::Reactive::new(Visionary {
    name: "Ada".to_string(),
    last_name: "Lovelace".to_string(),
});

println!("{} was a visionary", *visionary.get_full_name());
// LOGS: Ada Lovelace was a visionary
```

`Visionary` looks like an ordinary struct and `full_name` looks like an ordinary trait method. But what makes them special is that every field becomes reactive state, and `full_name` becomes a derived value that recomputes whenever `name` or `last_name` changes. This allows the business logic to stay declarative, and the reactive graph keeps it consistent.

The main benefit of reactivity is that you can add effects that watch and react to the data. An effect re-runs whenever the values it reads change:

```rust
use rsconnect::{effect, run_action};

// Building on the Visionary struct and VisionaryDerived trait from above:
let mut visionary = visionary::Reactive::new(Visionary {
    name: "Ada".to_string(),
    last_name: "Lovelace".to_string(),
});

effect({
    let visionary = visionary.clone();
    move || println!("{} was a visionary", *visionary.get_full_name())
});
// LOGS: Ada Lovelace was a visionary

run_action(|| {
    visionary.change_name(|name| *name = "Luis".to_string());
    visionary.change_last_name(|last_name| *last_name = "Alvarez".to_string());
});
// LOGS: Luis Alvarez was a visionary
```

`#[reactive]` and `#[reactive_derived]` are your primary tools for reactivity in Rust. The rest of `rsconnect` (signals, derived values, effects, scopes, async resources) is there when you want to work with the primitives directly. This overview will give you a sufficient understanding of the library; the API section covers every public item.

### Integrations with UI libraries

`rsconnect` also provides and maintains integrations between our reactive signals / structs and UI libraries:

- [GPUI](https://github.com/zed-industries/gpui): [`rsconnect_gpui`](https://github.com/guitarino/rsconnect/tree/main/rsconnect_gpui/README.md)
- [Freya](https://github.com/freya-rs/freya): [`rsconnect_freya`](https://github.com/guitarino/rsconnect/tree/main/rsconnect_freya/README.md)
- [Floem](https://github.com/lapce/floem): [`rsconnect_floem`](https://github.com/guitarino/rsconnect/tree/main/rsconnect_floem/README.md)

Every binding allows you to read rsconnect state from your UI like any other value. Reading a value inside a view, component render, or effect subscribes that context to it automatically, so you never have to write a notify call or manage a subscription by hand. Each crate's README shows a full rendered example.

## Use reactive structures for your state!

State management is one of the most diverse and contested areas of software development. Every sizable UI application ends up with shared state, derived values, and updates that must reach every dependent piece of logic in the right order. Done by hand, that wiring grows with the codebase: business logic gets tied to the concepts of the state management library, its quirks propagate throughout the codebase and its interface adds significant boilerplate on top of your code.

`rsconnect`'s goal is to reduce these problems by:

1.  Advocating for ordinary structs and traits. Your state and your business logic is a set of connected structs and traits you define yourself, decorated by our provided macros.

2.  Staying unopinionated. `rsconnect` uses [samara-signals](https://github.com/wuzekang/samara) under the hood, but its interface is independent and allows integration with other reactive systems (see [Remotes](#remotes-bridging-to-other-reactive-systems)).

3.  Keeping the interface small. Two attribute macros (`reactive` and `reactive_derived`) and one function (`effect`) is all you need for full-fledged reactivity. More tools are available for you but are not required.

Fine-grained reactivity with automatic dependency tracking rewards splitting code into small, loosely dependent pieces of data and writing logic declaratively. In Rust that pairing has real room to pay off: `samara` brings a proven push-pull propagation algorithm to the language, with glitch-free updates, equality short-circuiting for derived values, and requires no garbage collector or per-node reference counting. `rsconnect` handles the creation of signals for you and allows you to just declare that profit follows from revenue and cost, or that a greeting follows from a name and an address.

## Installation

```bash
cargo add rsconnect rsconnect_macros
```

Both crates belong in your dependencies: the macros crate generates code that refers to `rsconnect::*`, so the runtime crate must be present next to it. `rsconnect_macros` is the crate you touch day to day; `rsconnect` provides the primitives and the engine behind them.

## Core Concepts & Usage

### What is signals-based reactivity?

Signals-based reactivity is an approach to state management built on declarative, automatic data flow. It involves:

- **Reactive values (signals):** pieces of state that notify their dependents when they change.
- **Derived values (computeds and memos):** values computed from other reactive values. They memoize their result and recompute only when a dependency changes.
- **Effects:** functions that re-run in response to changes in the reactive values they read, typically performing side effects.

When a value changes, the system identifies and re-executes only the specific computations and effects that depend on it. This fine-grained approach keeps updates efficient and makes data flow easy to reason about. The engine underneath is [samara-signals](https://github.com/wuzekang/samara), which implements link/version-based dependency tracking with glitch-free updates and equality short-circuiting, and whose benchmark suite measures steady-state memo updates scaling linearly with graph size. `rsconnect` wraps it with its own types, so the engine stays an implementation detail you never have to think about.

### Creating reactive structs: `#[reactive]`

The most convenient way to use signals is through reactive structs. The `#[reactive]` attribute turns a plain struct into a reactive object: every field becomes an independently tracked signal, owned by a scope that dies with the object. The companion `#[reactive_derived]` attribute, covered in the next section, adds derived values described as trait methods.

Reactive structs hold ordinary field types. This one has collections, a derived count, and an effect watching the result:

```rust
use rsconnect::effect;
use rsconnect_macros::{reactive, reactive_derived};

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

let mut person = person::Reactive::new(Person {
    name: "Nicola Geiger".to_string(),
    children: vec!["Andrea Geiger".to_string(), "Vanessa Fabrega".to_string()],
    grandchildren: vec![],
});

effect({
    let person = person.clone();
    move || {
        println!(
            "{} has {} descendants",
            *person.get_name(),
            *person.get_descendants_count()
        );
    }
});
// LOGS: Nicola Geiger has 2 descendants

person.change_grandchildren(|grandchildren| {
    grandchildren.push("Alexa Fabrega-Geiger".to_string());
});
// LOGS: Nicola Geiger has 3 descendants
```

- **Fields become reactive properties:** each field is an independent signal; reads track dependencies and writes notify dependents.
- **Trait methods become computed values:** `descendants_count` is memoized and recomputes only when `children` or `grandchildren` change and someone reads it.
- **`change_*` closures are your actions:** they mutate the field in place through `&mut T`, so field types do not need to be cloneable. Each returns `&mut Self`, so changes chain in a single expression.

`person::Reactive` is a cheap handle around shared state (`Rc` internally): cloning only increments a reference count, so every clone points to one object with no field copying. The handle survives `Box` and moves, and dropping the last reference disposes the object's scope and removes its nodes from the graph. Generated accessors carry your fields' visibility, so mark a field `pub` when other modules need to read or change it.

### Cloning into an inert struct

`Into` converts a reactive object back into its plain struct form, reading each field out of its signal. Reach for it when state has to leave the graph: a snapshot for code that knows nothing about signals, or values stored outside the reactive system.

```rust
use rsconnect_macros::reactive;

#[reactive(report)]
struct Report {
    title: String,
    pages: u32,
}

let mut report = report::Reactive::new(Report {
    title: "Q3 Results".to_string(),
    pages: 12,
});

report.change_pages(|pages| *pages = 14);

let inert: Report = (&report).into();

report.change_pages(|pages| *pages = 16);

assert_eq!(inert.title, "Q3 Results");
assert_eq!(inert.pages, 14); // the snapshot keeps its value
```

The inert struct keeps the values from conversion time; later changes stay out of it. Every field type must be `Clone`. A field that is itself a reactive struct clones as a handle instead, so both structs share one live nested object whose signals keep tracking.

### Syncing with an inert struct

`InertSync` moves values in both directions between a reactive object and its plain struct form. `sync_from` pushes each inert field value into its signal; `sync_to` reads each value back out into an inert object. It is the two-way counterpart of the `Into` conversion, with the same bounds: every field type must be `Clone`, and the struct's own where-clause predicates carry through to the impl.

```rust
use rsconnect::InertSync;
use rsconnect_macros::reactive;

#[reactive(report)]
struct Report {
    title: String,
    pages: u32,
}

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
```

Each sync overwrites every field in one direction; there is no per-field merging, so sync a direction as a whole. `sync_from` batches its writes with `run_action`, so effects observe one consistent state and flush exactly once per sync instead of once per field; `sync_to` only reads signals, so it notifies nothing. Like the conversion, syncing only reads and writes existing signals and adds nothing to the graph, and a nested reactive field syncs as a shared handle rather than a copy.

### Observing every field

`observe_all` performs a tracked read of every field's signal. Inside an effect it subscribes to the entire object without your code naming any field. That makes it useful for change counters, and for saving or syncing whole objects whenever any field changes, paired with `sync_to`, the `Into` conversion, or your own persistence code. No field bounds are needed: unlike the conversion and the sync, observation only reads.

```rust
use rsconnect::{effect, Observe};
use rsconnect_macros::reactive;

#[reactive(report)]
struct Report {
    title: String,
    pages: u32,
}

let mut report = report::Reactive::new(Report {
    title: "Q3 Results".to_string(),
    pages: 12,
});

let changes = std::rc::Rc::new(std::cell::Cell::new(0));

effect({
    let report = report.clone();
    let changes = changes.clone();
    move || {
        report.observe_all(); // subscribe to every field; no value read here
        changes.set(changes.get() + 1);
        println!("the report has changed {} time(s)", changes.get());
    }
});
// LOGS: the report has changed 1 time(s)

report.change_pages(|pages| *pages = 14);
// LOGS: the report has changed 2 time(s)

report.change_title(|title| *title = "Q3 Final".to_string());
// LOGS: the report has changed 3 time(s)
```

Observation covers one object instance and its own fields. A nested reactive field is observed as a handle: swapping the nested object re-runs the effect, but changes inside the nested object do not reach it through the parent's observation.

### Derived values: `#[reactive_derived]`

A trait with default method bodies describes how a reactive object's derived values are computed. Each method becomes a memo: evaluated lazily, recomputed when its dependencies change, and propagated only when the result actually changes. The macro generates a `get_<method>()` accessor for every method, returning a borrowed view (`ComputedRef`) that dereferences to the value:

```rust
use rsconnect::effect;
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

let mut business = business::Reactive::new(Business {
    item_price_dollar: 20.0,
    items_sold: 6,
    item_cost_dollar: 10.0,
    items_produced: 10,
});

effect({
    let business = business.clone();
    move || {
        println!(
            "revenue {}, cost {}, profit {}",
            *business.get_total_revenue_dollar(),
            *business.get_total_cost_dollar(),
            *business.get_profit_dollar()
        );
    }
});
// LOGS: revenue 120, cost 100, profit 20

business.change_item_price_dollar(|price| *price = 30.0);
// LOGS: revenue 180, cost 100, profit 80
```

Derived values can read derived values: `profit_dollar` calls the two getters above, so relationships compose into chains without any bookkeeping. This is where the reduction of bugs compounds. Each relationship exists in exactly one place, stated once, and every consumer sees the same consistent numbers. A struct can carry several derived traits at once by listing their module names on `#[reactive]`, which splits a large derivation across focused traits.

### Actions and batching

Every write notifies its dependents right away. Sometimes several writes belong together, and `run_action` batches them: notifications are deferred until the action completes, so effects observe one consistent state and flush exactly once. Batches are depth-counted, nested calls compose, and only the outermost one flushes. The closure's return value passes through.

```rust
use rsconnect::{effect, run_action, signal};

let count = signal(0);

effect(move || println!("Counter value: {}", count.get()));
// LOGS: Counter value: 0

count.set(1);
// LOGS: Counter value: 1 (each write notifies on its own)

count.set(2);
// LOGS: Counter value: 2

run_action(|| {
    count.set(3);
    count.set(4);
    println!("Inside action, all changes batched.");
});
// LOGS: Inside action, all changes batched.
// LOGS: Counter value: 4 (the effect runs once)
```

rsconnect also enforces borrow discipline: reading a signal while it is being written, or writing one inside another's update closure without batching, panics with a clear message instead of letting you observe inconsistent state. `run_action` is how you express that changes belong together.

### Composing reactive structs

Reactive structs compose by being fields of other reactive structs. A nested object keeps its own signals, memos, and scope, and its getters are callable through the parent:

```rust
use rsconnect::{effect, run_action};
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
}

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

effect({
    let business = business.clone();
    move || println!("profit {}", *business.get_profit_dollar())
});
// LOGS: profit 20

run_action(|| {
    business.change_sales(|sales| {
        sales.change_item_price_dollar(|price| *price = 30.0);
    });
});
// LOGS: profit 80
```

A derived value can read across the boundary: `profit_dollar` calls getters on both children. The example above changes the nested field through a closure inside `run_action`, batching the whole mutation into one propagation pass. You can also reach the nested field directly, without batching: `get_mut_<field>` returns a `ReactiveBorrowGuard`, and `into_borrow` turns it into the nested object's borrow type, whose change methods mutate its own fields, notify dependents right away, and return `&mut Self` so changes chain.

```rust
business.get_mut_sales()
    .into_borrow()
    .change_item_price_dollar(|price| *price = 30.0)
    .change_items_sold(|sold| *sold = 7);
// LOGS: profit 110 (revenue 210 - cost 100)
```

Dropping the outer object disposes the nested graph with it, because each object owns its scope and the scopes fall together.

Generic structs and traits are supported through annotations on the attributes; the integration tests in this repository show those forms end to end.

### Derived traits compose

A derived trait is an interface over getters, and that makes it compose freely in both directions. A reactive object carries any number of derivations at once: list each module on `#[reactive]` and every listed derivation is wired into the object alongside its fields. A derivation runs the other way too: one trait can serve several reactive objects of different shapes, because its body only needs the getters it reads to exist on each parent. Getters come from fields or from other derivations, so a rule stated once attaches to data that looks nothing alike.

```rust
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
```

Each parent gets its own independent memos, so a rule shared across shapes never couples their state.

### Effects

`effect` runs its closure immediately in a tracking context, subscribes to whatever it reads, and re-runs when those values change. It returns a handle you can dispose to stop it. An effect owns everything it creates: nested effects are torn down after each run and rebuilt on the next, so they never accumulate. Cloning a reactive struct into the closure keeps the object alive for as long as the effect lives, by design.

```rust
use rsconnect::effect;
use rsconnect_macros::{reactive, reactive_derived};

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

let mut item = item::Reactive::new(Item { a: 100, b: 200 });

let handle = effect({
    let item = item.clone();
    move || println!("c = {}", *item.get_c())
});
// LOGS: c = 300

item.change_a(|a| *a = 200);
// LOGS: c = 400

handle.dispose();

item.change_a(|a| *a = 300);
// (nothing is logged: the effect is disposed)
```

For effects that write signals they depend on, `effect_recursive` re-runs until the graph settles instead of deferring the invalidation.

### Effect cleanup

`on_cleanup` registers a callback for the end of the current execution session. Inside an effect, cleanup callbacks fire at the end of each run, right before the next re-run, and once more when the effect is disposed. Inside a scope, they fire in reverse registration order when the scope is disposed.

```rust
use rsconnect::{effect, on_cleanup, signal};

let a = signal(100);

let handle = effect(move || {
    let value = a.get();
    println!("setup {}", value);
    on_cleanup(move || println!("cleanup {}", value));
});
// LOGS: setup 100

a.set(200);
// LOGS: cleanup 100
// LOGS: setup 200

handle.dispose();
// LOGS: cleanup 200
```

This pairs well with side effects that acquire something per run: tear the previous acquisition down in the cleanup, set the new one up in the body, and the effect stays leak-free across re-runs and disposal.

### Scopes and disposal

Everything created inside a `scope` (signals, derived values, effects, nested scopes) is owned by that scope, and disposing it cleans all of it up. Disposal cascades down the tree: dropping an outer scope disposes everything nested inside. Reactive structs already own their scopes and dispose them on drop, so primitive-level cleanup matters when you build reactive machinery by hand or group user-created state.

- `scope(f)` runs `f` once and returns the new scope.
- `scope_with(f)` also hands back `f`'s result alongside the scope.
- `scoped(f)` returns a closure that creates a fresh child scope per call, capturing its parent when `scoped` is called.

```rust
use rsconnect::{count, on_cleanup, scope, signal};

let baseline = count();

let handle = scope(|| {
    let _secret = signal(42);
    on_cleanup(|| println!("scope cleaned up"));
});
// (nothing is logged yet)

handle.dispose();
// LOGS: scope cleaned up

assert_eq!(count(), baseline); // the graph is back to its baseline
```

A scope that is never disposed still gets cleaned up when its thread ends: `on_cleanup` callbacks fire while the reactive system is still alive, so write them to be safe at thread exit. Misuse panics rather than corrupting memory. The underlying engine detects use-after-dispose, borrow conflicts, and dependency cycles with explicit panic messages in debug and release builds, and debug builds also track creation locations.

### Reactive setup

Applications own state the way they own views: create it once, hand it out, and tear its graph down when the UI goes away. `ReactiveSetup` bundles a state factory with scoped mounting, so that pattern has one home in `rsconnect` itself:

```rust
use rsconnect::{ReactiveSetup, effect};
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

let setup = ReactiveSetup::new(|| counter::Reactive::new(Counter { count: 0 }));
let (mut counter, scope) = setup.mount();

effect({
    let counter = counter.clone();
    move || println!("doubled: {}", *counter.get_doubled())
});
// LOGS: doubled: 0

counter.change_count(|count| *count += 21);
// LOGS: doubled: 42

scope.dispose(); // the state and everything its factory built leave the graph
```

Each `mount` runs the factory inside a fresh scope that owns everything the state is built from: signals, computeds, effects, nested scopes, and resources. Disposing the returned scope tears all of it down at once. Each mount hangs off the scope that was ambient when the setup was constructed, normally the root outside any tracking context, so disposing an enclosing effect never purges mounted state and mounting from inside a render body stays safe. The recorded parent is a node key valid only on the thread that built the setup, so construct it at init and mount on that thread. Cloning a setup shares the factory, so one bundle hands out as many independent instances as you need.

The UI bindings wire that disposal to component and view lifetimes, so application state cleans up with the UI that owns it:

- [Freya](https://github.com/freya-rs/freya): [`use_reactive_provider`](https://github.com/guitarino/rsconnect/tree/main/rsconnect_freya/README.md) lets a component own a setup's state and provide it to descendants; `use_reactive_state` reads it back with subscriptions. The scope disposes when the component unmounts.
- [GPUI](https://github.com/zed-industries/gpui): [`use_reactive_provider`](https://github.com/guitarino/rsconnect/tree/main/rsconnect_gpui/README.md) creates state scoped to a view entity, disposed when gpui releases it. A component context layer shares mounted state or plain values down a component hierarchy: `ReactiveChild` records each edge automatically while the parent renders, and provide/consume hooks read the nearest provided value.
- [Floem](https://github.com/lapce/floem): [`use_reactive_provider`](https://github.com/guitarino/rsconnect/tree/main/rsconnect_floem/README.md) lets a view own a setup's state and provide it to its subtree; `use_reactive_state` reads it back with subscriptions. Disposing the providing scope tears the state's graph down.

### Context

Context is typed, scope-aware dependency injection. `provide_context` offers a value in the current scope, visible to all child scopes; `use_context` walks up the parent chain and returns `Option<T>`. One value per type at a time: re-providing the same type overwrites the previous one. It is a comfortable way to share configuration or services across a tree of reactive objects.

```rust
use rsconnect::{provide_context, scope, use_context};

scope(|| {
    provide_context(7i32);

    scope(|| {
        assert_eq!(use_context::<i32>(), Some(7)); // child scopes see the context
    });
});

assert_eq!(use_context::<i32>(), None); // gone with the scope
```

`has_context::<T>()` checks the current scope or any parent; `has_local_context::<T>()` checks the current scope only.

### Async resources

`resource` pairs a fetch closure with reactive dependency tracking. The closure runs synchronously on every (re)fetch, and the signals it reads become the resource's dependencies. When a dependency changes (or the current scope is disposed), the resource cancels the in-flight future and refetches, so a stale result is never written. While refetching, `value` keeps the previous result and `loading` is true. Errors are not modeled: make the output a `Result` when a fetch can fail.

The fetch future is handed to a spawner you provide, which decides how it is driven: any single-threaded executor (`tokio::task::spawn_local`, `wasm_bindgen_futures::spawn_local`, a custom event loop), or inline with `futures::executor::block_on`:

```rust
use rsconnect::{resource, signal};

let user_id = signal(1);

// A spawner that runs each fetch to completion inline.
let user = resource(futures::executor::block_on, move || {
    let id = user_id.get(); // tracked: becomes a dependency
    async move { format!("user{id}") }
});

assert_eq!(user.value.get(), Some("user1".to_string()));

user_id.set(2); // triggers a refetch
assert_eq!(user.value.get(), Some("user2".to_string()));
```

If your application uses one runtime, wrap `resource` once in a small helper so callers don't pass the spawner repeatedly. Both `value` and `loading` are ordinary signals, so effects and derived values can read them.

For async work outside resources, `scoped_future(future)` wraps a future so it belongs to the current scope: it keeps the scope bound across `.await` points (`use_context`, `on_cleanup`, and newly created reactive values stay with it) and cancels (resolving to `None`) when the scope is disposed or an enclosing effect re-runs. Pass it to any single-threaded executor.

### Threads

Every handle (`Signal`, `Computed`, `Effect`, `Scope`, and macro-generated reactive objects) belongs to the thread that created it: none are `Send` or `Sync`. Each thread runs its own independent reactive graph, which is what lets the engine skip locks and reference counting. A reactive object cannot be moved to another thread, so two threads cannot work on the same instance.

One way of working across threads is to send plain data and rebuild the reactive state on the receiving thread. One thread owns the object and writes to it. On that thread, an effect calls `observe_all`, which fires whenever any field changes. When it fires, the effect converts the object to a plain struct with `Into` or `sync_to`. That struct holds ordinary values, so it can cross a channel. The other threads receive it, build their own reactive object from it with `Reactive::new`, and call `sync_from` to push each new snapshot into their local copy. Their effects then run against data that stays current.

[`tests/12_thread_sync.rs`](https://github.com/guitarino/rsconnect/tree/main/rsconnect/tests/12_thread_sync.rs) shows this across three threads: a writer owns a scene and edits its list of objects, while a renderer and a collision checker each keep a local copy and run their own effects over it.

One benefit of this approach is that you do not have to write the snapshot and sync code field by field. The macro generates the conversion and the sync from the struct's fields, and `observe_all` watches every one of them. A new field is included automatically, so the threading code stays correct as the object grows.

## Remotes: bridging to other reactive systems

Your reactive state can live in another reactive library too. A **remote** copies every signal and computed you create into that library as a remote signal, so its effects watch your state and re-run when it changes. You write the bridge in your own crate as a `Remote` descriptor: one field per hook. `rsconnect` forwards the hooks.

Two remotes ship with this workspace and show the pattern end to end: [`rsconnect_freya`](https://github.com/guitarino/rsconnect/tree/main/rsconnect_freya/README.md) for Freya apps and [`rsconnect_floem`](https://github.com/guitarino/rsconnect/tree/main/rsconnect_floem/README.md) for Floem apps.

Register a remote with `add_remote` before you create state, so every signal you create afterwards gets its remote signal. From then on, every signal or computed creation, every tracked read, and every disposal is forwarded to the remote.

Here's an example where `ui_signals` stands in for the reactive library you are bridging to. It has signals and effects of its own. A bridge lets an effect on either side see changes from the other. `UI_REMOTE` is that bridge, and the section below builds one:

```rust
use rsconnect::{add_remote, run_action};
use rsconnect_macros::reactive;
use ui_signals::Effect;

#[reactive(counter)]
struct Counter {
    count: i32,
}

// Register before creating state, so its signals get remote signals.
add_remote(UI_REMOTE);

let mut counter = counter::Reactive::new(Counter { count: 0 });

// The effect reads the field, subscribes to it, and re-runs whenever `count`
// changes. An untracked read would not subscribe.
Effect::new({
    let counter = counter.clone();
    move || println!("count is {}", *counter.get_count())
});
// LOGS: count is 0

run_action(|| {
    counter.change_count(|count| *count += 1);
    counter.change_count(|count| *count += 1);
});
// LOGS: count is 2 (both writes flush once, on both sides)
```

Reads that track dependencies (`get`, `read`, `with`, `track`) reach the remote's `read_signal` hook, which is where the other library subscribes its current effect. Untracked reads (`peek`, `get_untracked`, `with_untracked`) stay inside rsconnect, so they opt out of the coupling the same way `rsconnect::untrack` does on this side. `run_action` chains through every registered remote, so both libraries defer notifications and flush once with a consistent state. `untrack` chains the same way, for tracking.

### Scheduling a remote's effects

A remote copies your state into another reactive library as remote signals. By default the remote writes them the moment your state changes, so that library's effects run right away (some libraries defer effect runs to their next update). For each remote you can decide when those effects run instead: register with `add_remote_with_options` and a scheduler, and the remote waits for the scheduler to write its remote signals.

A 3D application is the common case. It notifies the UI about objects in the scene. Updating the UI mid-frame is unacceptable for performance, so you can schedule those updates for the end of the frame by providing the scheduler when adding the remote.

```rust
use rsconnect::{RemoteOptions, RemoteScheduler, add_remote_with_options};

struct EndOfFrameScheduler;

impl RemoteScheduler for EndOfFrameScheduler {
    fn schedule(&self, fun: Box<dyn Fn()>) {
        // Run `fun` at the end of the current frame, however your
        // application queues work.
        queue_for_end_of_frame(fun);
    }
}

add_remote_with_options(
    UI_REMOTE,
    RemoteOptions {
        scheduler: Some(Box::new(EndOfFrameScheduler)),
    },
);
```

Scheduled updates run on the thread that registered the remote, and each runs exactly once. A scheduler may run several inside one GUI batch; effects then re-run once with the latest state. `add_remote` registers without a scheduler, and every write is applied immediately.

If you update one signal several times before draining the queue, each queued write runs its effects separately, so the same effects may re-run multiple times with the same final state. Wrap the drain in `rsconnect::run_action` to batch those writes; each effect then runs once.

### Implementing your own remote

`rsconnect::Remote` describes your bridge: one field per hook, every one of them a function pointer. Your library owns the per-node state, and each hook is where you build it or clean it up. Build the descriptor at runtime, or export it as a `const`. The second is convenient, because registration then takes one named value. This bridge keeps its remote signals in a thread-local map keyed by node key, which suits a graph that lives on one thread:

```rust
use rsconnect::{NodeKey, Remote, Scope, current_effect, read_signal_by_key, untrack};
use std::cell::RefCell;
use std::collections::HashMap;
use ui_signals::{Signal, batch, untrack as suspend_tracking};

thread_local! {
    /// One remote signal per node, plus the scope owning its effect.
    static SIGNALS: RefCell<HashMap<NodeKey, (Signal<Empty>, Scope)>> = RefCell::new(HashMap::new());
}

/// A remote signal carries no value, only change notifications. `PartialEq`
/// reports false, so every write notifies subscribers.
struct Empty;

impl PartialEq for Empty {
    fn eq(&self, _other: &Self) -> bool {
        false
    }
}

fn create_signal(key: NodeKey) {
    if SIGNALS.with(|signals| signals.borrow().contains_key(&key)) {
        return;
    }

    // Build outside the borrow: the effect runs now and re-enters these hooks.
    let signal = Signal::new(Empty);
    let scope = rsconnect::scope(move || {
        rsconnect::effect(move || {
            read_signal_by_key(key);
            untrack(|| *signal.write() = Empty);
        });
    });

    SIGNALS.with(|signals| signals.borrow_mut().insert(key, (signal, scope)));
}

fn read_signal(key: NodeKey) {
    if current_effect().is_some() {
        // An rsconnect effect is running, not the library's.
        // Exiting early here helps prevent infinite loops.
        return;
    }
    SIGNALS.with(|signals| {
        if let Some((signal, _)) = signals.borrow().get(&key) {
            signal.read();
        }
    });
}

fn remove_signal(key: NodeKey) {
    // Remove before disposing: disposal re-enters the map.
    let scope = SIGNALS
        .with(|signals| signals.borrow_mut().remove(&key))
        .map(|(_, scope)| scope);
    if let Some(scope) = scope {
        scope.dispose();
    }
}

fn on_remote_cleanup() {
    let scopes: Vec<Scope> = SIGNALS.with(|signals| {
        let mut signals = signals.borrow_mut();
        let collected = signals.values().map(|(_, scope)| *scope).collect();
        signals.clear();
        collected
    });
    for scope in scopes {
        scope.dispose();
    }
}

pub const UI_REMOTE: Remote = Remote {
    create_signal,
    read_signal,
    remove_signal,
    untrack: suspend_tracking,
    run_action: batch,
    on_remote_cleanup,
};
```

The effect built in `create_signal` tracks the node through `read_signal_by_key`, so it re-runs when the node changes. `read_signal` subscribes the library's current effect with `signal.read()`.

## API Documentation

### Attribute macros (`rsconnect_macros`)

#### `#[reactive(module_name, derived_paths...)]`

Applied to a struct with named fields. The argument list is a module name followed by zero or more derived module paths:

```rust
#[reactive(business, business_derived -> <Data::Address>)]
```

- `module_name`: the module generated next to your struct, holding the reactive types.
- Derived paths: modules whose `Struct` gets constructed and wired into the object. Each one gains a `derived_<name>()` accessor. Annotate a path with `-> <Generics>` when associated types or generic arguments are involved.

Avoid `super::` in these paths. The macro places generated code inside a new module, so `super::` resolves relative to that module rather than to where the attribute was written. Prefer plain module names or `crate::` paths.

What the macro generates for a struct `Foo`:

- `mod module_name` holding `Reactive`, `ReactiveWeak`, and a private `ReactiveData` that owns one signal per field plus the object's scope.
- `Reactive::new(init: Foo) -> Reactive`, which constructs the object and its wired derived structs.
- `get_<field>(&self) -> SignalReadGuard<'_, T>` and `change_<field>(&mut self, |&mut T|) -> &mut Self` for every field; the returned borrow lets further changes chain. Accessor visibility follows the field's visibility.
- `get_mut_<field>(&self) -> ReactiveBorrowGuard<T>` for every field. On a nested reactive field, `into_borrow` yields the nested object's borrow type, whose change methods mutate its own fields directly (see Composing reactive structs).
- `Into<Foo> for &Foo`: a shallow clone into the plain struct form, reading each field out of its signal. Field types must be `Clone`; a nested reactive field clones as a handle and stays shared with the original (see Cloning into an inert struct).
- `InertSync<Foo> for Reactive`: two-way field syncing with the plain struct form. `sync_from(&mut self, &Foo)` writes each inert field value into its signal; `sync_to(&self, &mut Foo)` reads each value back out. Same `Clone` bounds and where-clause carry-through as the `Into` conversion (see Syncing with an inert struct).
- `Observe for Reactive`: `observe_all(&self)` performs a tracked read of every field's signal, so the active effect subscribes to the whole object. No field bounds required (see Observing every field).
- `Clone` (just a reference count increment over shared state), `downgrade`/`upgrade` for weak handles, and an implementation of `ReactiveSource`.
- A `Drop` implementation that disposes the object's scope, removing its nodes from the graph.

Generics on the struct are carried through to every generated item.

#### `#[reactive_derived(derived_module_name, reactive_paths...)]`

Applied to a trait whose methods have default bodies. The argument list is a module name followed by one or more reactive object paths:

```rust
#[reactive_derived(person_derived, person -> <Address: ToString>)]
```

Method constraints: functions only; exactly one `&self` parameter; a concrete return type (`impl Trait` is rejected); and a default body, which the macro moves into a memo.

What the macro generates:

- The trait, redefined so each method `foo` becomes `get_foo(&self) -> ComputedRef<'_, R>`, implemented on every listed reactive path.
- `mod derived_module_name` holding a `Struct` with one `Computed` memo per method and its own scope, disposed on drop, plus private bridge traits connecting the memos to the reactive objects.
- Memo bodies may read field getters, other derived getters in the same or another module, and getters of nested reactive structs.

Reactive path forms:

- `path`: no generics.
- `path -> <Generics>`: restate the reactive object's generic parameters.
- `path -> <Generics> -> <PassedGenerics>`: also pass generic arguments through to associated types.

Avoid `super::` in reactive paths for the same reason: they resolve inside the generated module, not at the attribute site. Prefer plain or `crate::` paths.

One derived trait can be listed by several reactive structs; each instance gets independent memos. The integration tests in this repository show generics, shared derived traits, and cross-module wiring end to end.

### Signals (`rsconnect`)

#### `signal(initial: T) -> Signal<T>`

Creates reactive state. `Signal<T>` is a cheap `Copy` handle; reads are tracked by the active effect and writes invalidate dependents.

- `get() -> T`: tracked read, cloning the value (requires `T: Clone`).
- `read() -> SignalReadGuard<'_, T>`: tracked borrow; dereferences to `T`.
- `peek() -> SignalReadGuard<'_, T>`: borrow-check without tracking.
- `get_untracked() -> T`: untracked read, cloning.
- `set(value: T)`: overwrite and notify.
- `set_silent(value: T)`: overwrite without notifying; dependents keep stale results until something else invalidates them.
- `update(|&mut T|)`: mutate in place and notify, no clone needed.
- `with(|&T| -> O) -> O`: tracked callback borrow, no clone needed.
- `with_untracked(|&T| -> O) -> O`: untracked callback borrow, no clone needed.
- `write() -> SignalWriteGuard<'_, T>`: exclusive borrow; subscribers are notified when the guard drops.
- `toggle()` on `Signal<bool>`.
- `track()`, `exists()`, `key()`, `created_at()` for graph-level work.

Guards are temporary by default. A guard bound to a local holds its borrow until the end of the enclosing scope, so prefer expression form or release it early; a held read guard blocks writes and panics with a clear message.

```rust
use rsconnect::{effect, signal};

let nolan_films = signal(vec!["Interstellar", "Inception", "The Dark Knight"]);

effect(move || {
    println!("We have {} Nolan films", nolan_films.read().len());
});
// LOGS: We have 3 Nolan films

nolan_films.update(|films| films.push("Tenet"));
// LOGS: We have 4 Nolan films
```

### Derived values (raw primitives)

#### `memo(getter) -> Computed<T>` where `T: PartialEq`

Creates a lazily evaluated derived value. It recomputes only when read while dirty, and propagates only when the result differs from the previous one.

#### `computed(getter) -> Computed<T>` where getter takes `Option<T>`

Like `memo`, but the closure receives the previous value and there is no equality check. Use it when the getter needs the previous result.

Both return a `Computed<T>` with:

- `read() -> ComputedRef<'_, T>`: tracked borrow view; dereferences to `T`.
- `peek() -> ComputedRef<'_, T>`: untracked borrow view; refreshes lazily if dirty.
- `get() -> T`: tracked read, cloning (requires `T: Clone`).
- `get_untracked() -> T`: untracked read, cloning.
- `with(|&T| -> O) -> O` / `with_untracked(|&T| -> O) -> O`: callback borrows, tracked and untracked.
- `track()`, `exists()`, `key()`, `created_at()` for graph-level work.

`ComputedRef` is nameable in type positions and struct fields, and creating one involves no heap allocation. While a guard is held, its computed cannot recompute: drop the guard before changing a dependency (recomputing against a live guard panics).

Functions that accept either kind of source can take `impl Readable<Value = T>`: the `Readable` trait provides `get`, `get_untracked`, `track`, `with`, and `with_untracked` uniformly over signals and computeds.

Dependency tracking is dynamic: every evaluation re-collects its dependencies, so a branch that stops reading a value stops depending on it.

```rust
use rsconnect::{effect, memo, signal};

let mother = signal(55_000);
let father = signal(34_000);
let son = signal(15_000);
let taxable = signal(true);

let total_tax = memo(move || {
    println!("Calculating total tax");
    if taxable.get() {
        mother.get() / 5 + father.get() / 10 + son.get() / 20
    } else {
        0
    }
});

effect(move || println!("Total family tax: {}", total_tax.get()));
// LOGS: Calculating total tax
// LOGS: Total family tax: 15150

mother.set(65_000);
// LOGS: Calculating total tax
// LOGS: Total family tax: 17150

taxable.set(false);
// LOGS: Calculating total tax
// LOGS: Total family tax: 0

mother.set(75_000);
// (nothing is logged: the memo no longer depends on any income)
```

### Effects and batching (raw primitives)

#### `effect(effect: F) -> Effect`

Runs `F` immediately in a tracking context and re-runs it when dependencies change. `Effect::dispose()` stops it. Effects are `Copy` handles.

#### `effect_recursive(effect: F) -> Effect`

Like `effect`, but when the body writes a signal it depends on, it re-runs until the graph settles (a cascade to fixpoint) instead of deferring the invalidation.

#### `run_action(f) -> R`, `batch(f) -> R`, `start_batch()`, `end_batch()`

Depth-counted batching of notifications; only the outermost action flushes. `run_action` returns the closure's result and is the preferred form. `batch` is the direct equivalent with one difference: the batch depth is restored even if the closure panics, while `run_action` leaves it open (a panic mid-mutation already leaves the graph dirty).

#### `untrack(f) -> R`

Runs `f` without dependency tracking: signal reads inside do not subscribe the current effect. The current scope is preserved, so reactive values created inside `f` still belong to it. Use it when a reaction modifies a value it reads, so the modification cannot re-trigger the reaction in a loop.

```rust
use rsconnect::{effect, signal, untrack};

let first_name = signal("John");
let last_name = signal("Smith");

effect(move || {
    // `first_name` is read untracked, so changing it does not re-run the effect.
    let first = untrack(|| first_name.get());
    println!("{} {}", first, last_name.get());
});
// LOGS: John Smith

first_name.set("Kevin");
// (nothing is logged)

last_name.set("Doe");
// LOGS: Kevin Doe
```

#### `trigger(f)`

Runs `f` immediately as a tracked reactive operation.

#### `current_effect() -> Option<Effect>`

Returns the effect (or scope node) currently tracking signal reads, if any.

### Scopes

#### `scope(f) -> Scope`

Creates a new scope and runs `f` once inside it. Everything created during `f` is owned by the returned scope.

#### `scope_with(f) -> (T, Scope)`

Same as `scope`, but hands back `f`'s result alongside the new scope, so values created inside can be returned to the caller.

#### `scoped(f) -> impl Fn(T) -> (U, Scope)`

Returns a closure that executes `f` within a fresh child scope on every call. The parent scope is captured when `scoped` is called, not when the closure runs.

#### `Scope` methods

- `dispose()`: cleans up everything the scope owns, cascading to nested scopes and effects.
- `run(f)`, `new(key)`, `key()`: lower-level construction and identification.

#### `current_scope() -> Scope`, `root_scope() -> Scope`

The innermost scope or effect being executed (the root scope outside any reactive context), and the root every other scope descends from.

#### `cleanup()`

Runs pending cleanup for the reactive system.

#### `on_cleanup(f)`

Registers a callback fired at the end of the current execution session: in a scope, at disposal, in reverse registration order; in an effect, at the end of each run and on disposal. Panics outside any reactive scope. Callbacks should be safe to run at thread exit, since undisposed graphs are cleaned up when their thread ends.

### Reactive setup

#### `ReactiveSetup::new(create) -> ReactiveSetup<S>`

Bundles a state factory: `create: Fn() -> S` runs once per `mount`, inside a fresh scope. `ReactiveSetup<S>` is `Clone`; cloning shares the factory, so one bundle hands out many independent instances. The factory also stays available for testing state logic in isolation: call `mount` as many times as you need.

#### `mount(&self) -> (S, Scope)`

Creates the state inside a fresh scope and hands it back with the scope that owns it. Everything the factory built (signals, computeds, effects, nested scopes, resources) belongs to that scope: `Scope::dispose` tears the state and its whole graph down. The caller's location is recorded as the scope's creation location. The UI bindings call `mount` for you and tie the disposal to component and view lifetimes (see [Reactive setup](#reactive-setup) above).

### Context

#### `provide_context<T>(value: T)`

Provides a context value in the current scope. One value per type at a time; re-providing the same type overwrites the previous value. Child scopes see it through `use_context`.

#### `use_context<T: Clone>() -> Option<T>`

Walks the parent chain from the current scope and returns the first value of type `T`, or `None`.

#### `has_context<T>() -> bool`, `has_local_context<T>() -> bool`

Whether a context of type `T` exists in the current or any parent scope, and whether the current scope itself provides it.

### Async

#### `resource(spawner, func) -> Resource<T>`

`func: Fn() -> Fut` runs synchronously on every (re)fetch; the signals it reads become dependencies. A dependency change (or disposal of the current scope) cancels the in-flight future and refetches. The fetch future is wrapped as a `ScopedTask` and handed to `spawner: Fn(ScopedTask)`, which decides how it is driven. Fields: `value: Signal<Option<T>>` and `loading: Signal<bool>`; `Resource` is `Copy`. While refetching, `value` keeps the previous result. Errors are not modeled; make `T` a `Result` when a fetch can fail.

#### `scoped_future(future) -> ScopedFuture<F>`

Wraps a future so it belongs to the current scope: the scope is restored on every poll, so context and cleanup stay bound to it across `.await` points, and disposal of the scope (or a re-run of an enclosing effect) cancels it, resolving to `None`. Drive it from any single-threaded executor.

### Graph keys and introspection

#### `NodeKey`, `LinkKey`

Opaque identifiers of reactive nodes (signals, computeds, effects, scopes) and of dependency links between them. Keys are meaningful only within the thread-local graph that created them.

#### `Location`

The creation location tracked in debug builds; zero-sized in release.

#### `count() -> (usize, usize)`

The current counts of `(nodes, links)` in the reactive system. Useful for verifying that disposal returns the graph to its baseline.

#### `serialize() -> String`

The reactive graph serialized to JSON. Debug builds include node kinds and creation locations. Available with the `serde` feature.

#### `ReactiveSource`

The weak-reference bridge implemented by every macro-generated reactive object. Derived memos capture weak handles through it, so the reactive graph never keeps an owning object alive.

### Remotes

Bridge rsconnect state into another reactive library so effects there subscribe to it. Advanced usage; see the Remotes section above for the concept, the hook order, and a sketch of a bridge.

#### `add_remote(remote: Remote)`, `remove_remote(remote: Remote)`

Register or unregister a remote for the current thread. While registered, every signal or computed creation, tracked read, and disposal is forwarded to the remote, and `untrack` and `run_action` chain through it. `remove_remote` unregisters the remote and tears down its remote signals immediately; removing one that was never added is a no-op.

#### `Remote`

A descriptor for your remote: one field per hook, no fields holding data. The remote library owns its per-node state and teardown. Its fields:

- `create_signal: fn(NodeKey)`: a signal or computed was created; give the node its remote signal.
- `read_signal: fn(NodeKey)`: a tracked read occurred; forward it so the remote's current effect subscribes to the remote signal. Untracked reads (`peek`, `get_untracked`, `with_untracked`) do not call this.
- `remove_signal: fn(NodeKey)`: the node is being disposed; drop its remote signal.
- `untrack: fn(&dyn Fn())`: run the rest of the chain with dependency tracking suspended in both systems.
- `run_action: fn(&dyn Fn())`: run the rest of the chain as a transaction; both sides defer notifications and flush once.
- `on_remote_cleanup: fn()`: drop every remote signal the remote still holds.

#### `add_remote_with_options(remote: Remote, options: RemoteOptions)`

Register a remote like `add_remote`, but with a `RemoteOptions` value attached. Its one field is an optional scheduler that decides when the remote's effects run (see [Scheduling a remote's effects](#scheduling-a-remotes-effects)).

#### `RemoteOptions`, `RemoteScheduler`

`RemoteOptions { scheduler: Option<Box<dyn RemoteScheduler>> }`, derives `Default`. Without a scheduler (`None`, what `add_remote` registers), the remote writes its remote signals immediately. With one provided, each write goes to `RemoteScheduler::schedule(&self, fun: Box<dyn Fn()>)`, and the scheduler runs it on the registering thread at a time it chooses. Implementations must run every closure exactly once and must not add or remove remotes from inside `schedule` or a scheduled closure.

#### `with_remote_options(remote: &Remote, fun) -> R`

Run `fun` with the options `remote` was registered with, or `None` when it is not registered on this thread. Remote hooks use it to reach their scheduler.

## Further Reading

- [samara-signals](https://github.com/wuzekang/samara): the engine underneath `rsconnect`, with its propagation guarantees, misuse detection, and benchmark suite. Its API is also on [docs.rs](https://docs.rs/samara-signals).
- The `tests/` directory of this repository: end-to-end reactive structs, nested composition, shared derived traits, generics, and effect lifecycle patterns.
