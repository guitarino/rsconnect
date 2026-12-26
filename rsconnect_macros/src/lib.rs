//! # rsconnect_macros
//!
//! The attribute macros that turn plain structs and traits into reactive
//! structures, bringing fine-grained, signals-based reactive state to Rust.
//!
//! ```
//! use rsconnect_macros::{reactive, reactive_derived};
//!
//! #[reactive(visionary, visionary_derived)]
//! struct Visionary {
//!     name: String,
//!     last_name: String,
//! }
//!
//! #[reactive_derived(visionary_derived, visionary)]
//! trait VisionaryDerived {
//!     fn full_name(&self) -> String {
//!         format!("{} {}", *self.get_name(), *self.get_last_name())
//!     }
//! }
//!
//! fn main() {
//!     let visionary = visionary::Reactive::new(Visionary {
//!         name: "Ada".to_string(),
//!         last_name: "Lovelace".to_string(),
//!     });
//!
//!     println!("{} was a visionary", *visionary.get_full_name());
//!     // LOGS: Ada Lovelace was a visionary
//! }
//! ```
//!
//! `Visionary` looks like an ordinary struct and `full_name` looks like an
//! ordinary trait method. But what makes them special is that every field
//! becomes reactive state, and `full_name` becomes a derived value that
//! recomputes whenever `name` or `last_name` changes. This allows the
//! business logic to stay declarative, and the reactive graph keeps it
//! consistent.
//!
//! Reactivity pays off when something is watching. An effect re-runs whenever
//! the values it reads change:
//!
//! ```
//! use rsconnect::{effect, run_action};
//! use rsconnect_macros::{reactive, reactive_derived};
//!
//! // The same Visionary struct and VisionaryDerived trait as above:
//! #[reactive(visionary, visionary_derived)]
//! struct Visionary {
//!     name: String,
//!     last_name: String,
//! }
//!
//! #[reactive_derived(visionary_derived, visionary)]
//! trait VisionaryDerived {
//!     fn full_name(&self) -> String {
//!         format!("{} {}", *self.get_name(), *self.get_last_name())
//!     }
//! }
//!
//! fn main() {
//!     let mut visionary = visionary::Reactive::new(Visionary {
//!         name: "Ada".to_string(),
//!         last_name: "Lovelace".to_string(),
//!     });
//!
//!     effect({
//!         let visionary = visionary.clone();
//!         move || println!("{} was a visionary", *visionary.get_full_name())
//!     });
//!     // LOGS: Ada Lovelace was a visionary
//!
//!     run_action(|| {
//!         visionary.change_name(|name| *name = "Luis".to_string());
//!         visionary.change_last_name(|last_name| *last_name = "Alvarez".to_string());
//!     });
//!     // LOGS: Luis Alvarez was a visionary
//! }
//! ```
//!
//! Two attributes make up the interface. [`reactive`] turns a plain struct
//! into a reactive object; [`reactive_derived`] describes derived values as
//! trait methods. Each documents its argument forms, the code it generates,
//! and worked examples.
//!
//! ## Installation
//!
//! ```bash
//! cargo add rsconnect rsconnect_macros
//! ```
//!
//! Both crates belong in your dependencies: the macros generate code that
//! refers to `rsconnect::*`, so the runtime crate must be present next to
//! them. `rsconnect_macros` is the crate you touch day to day; `rsconnect`
//! provides the primitives and the engine behind them, wrapping
//! [samara](https://github.com/wuzekang/samara).

use proc_macro::TokenStream;
use syn::{Error, ItemStruct, ItemTrait, parse_macro_input};

mod attr_reactive;
mod attr_reactive_derived;
mod reactive;
mod reactive_derived;

/// Turns a plain struct into a reactive object: every field becomes an
/// independently tracked signal, owned by a scope that dies with the object.
///
/// The argument list is a module name followed by zero or more derived
/// module paths:
///
/// ```text
/// #[reactive(module_name)]
/// #[reactive(module_name, derived_module)]
/// #[reactive(module_name, derived_module -> <Generics>)]
/// ```
///
/// - `module_name`: the module generated next to your struct, holding the
///   reactive types.
/// - Derived paths: modules whose `Struct` gets constructed and wired into
///   the object. Each one gains a `derived_<name>()` accessor. Annotate a
///   path with `-> <Generics>` when associated types or generic arguments
///   are involved.
///
/// Avoid `super::` in these paths. The macro places generated code inside a
/// new module, so `super::` resolves relative to that module rather than to
/// where the attribute was written. Prefer plain module names or `crate::`
/// paths.
///
/// What the macro generates for a struct `Foo`:
///
/// - `mod module_name` holding `Reactive`, `ReactiveWeak`, and a private
///   `ReactiveData` that owns one signal per field plus the object's scope.
/// - `Reactive::new(init: Foo) -> Reactive`, which constructs the object
///   and its wired derived structs.
/// - `get_<field>(&self) -> SignalReadGuard<'_, T>` and
///   `change_<field>(&mut self, |&mut T|)` for every field. Accessor
///   visibility follows the field's visibility.
/// - `Clone` (just a reference count increment over shared state),
///   `downgrade`/`upgrade` for weak handles, and an implementation of
///   `rsconnect::ReactiveSource`.
/// - A `Drop` implementation that disposes the object's scope, removing its
///   nodes from the graph.
///
/// Generics on the struct are carried through to every generated item.
/// [`reactive_derived`] defines derived values as trait methods.
///
/// # Examples
///
/// ```
/// use rsconnect_macros::{reactive, reactive_derived};
///
/// #[reactive(visionary, visionary_derived)]
/// struct Visionary {
///     name: String,
///     last_name: String,
/// }
///
/// #[reactive_derived(visionary_derived, visionary)]
/// trait VisionaryDerived {
///     fn full_name(&self) -> String {
///         format!("{} {}", *self.get_name(), *self.get_last_name())
///     }
/// }
///
/// fn main() {
///     let visionary = visionary::Reactive::new(Visionary {
///         name: "Ada".to_string(),
///         last_name: "Lovelace".to_string(),
///     });
///
///     println!("{} was a visionary", *visionary.get_full_name());
///     // LOGS: Ada Lovelace was a visionary
/// }
/// ```
#[proc_macro_attribute]
pub fn reactive(attr: TokenStream, item: TokenStream) -> TokenStream {
    let attr_reactive = parse_macro_input!(attr as attr_reactive::ReactiveAttr);
    let item_struct = parse_macro_input!(item as ItemStruct);

    reactive::reactive(attr_reactive, item_struct)
        .unwrap_or_else(Error::into_compile_error)
        .into()
}

/// Turns a trait with default method bodies into derived values: each method
/// becomes a memo, evaluated lazily, recomputed when its dependencies
/// change, and propagated only when the result actually changes. The macro
/// generates a `get_<method>()` accessor for every method, returning a
/// borrowed view (`ComputedRef`) that dereferences to the value.
///
/// The argument list is a module name followed by one or more reactive
/// object paths:
///
/// ```text
/// #[reactive_derived(derived_module_name, reactive_path)]
/// #[reactive_derived(derived_module_name, reactive_path -> <Generics>)]
/// #[reactive_derived(derived_module_name, reactive_path -> <Generics> -> <PassedGenerics>)]
/// ```
///
/// - `derived_module_name`: the module generated next to your trait, holding
///   a `Struct` with one `Computed` memo per method and its own scope,
///   disposed on drop.
/// - Reactive paths: the reactive objects the derivation is implemented
///   for. Restate the object's generic parameters with `-> <Generics>`, and
///   pass generic arguments through to associated types with a second
///   `-> <PassedGenerics>`.
///
/// Method constraints: functions only; exactly one `&self` parameter; a
/// concrete return type (`impl Trait` is rejected); and a default body,
/// which the macro moves into a memo. Memo bodies may read field getters,
/// other derived getters in the same or another module, and getters of
/// nested reactive structs.
///
/// The trait is redefined so each method `foo` becomes
/// `get_foo(&self) -> ComputedRef<'_, R>`, implemented on every listed
/// reactive path. One derived trait can be listed by several reactive
/// structs; each instance gets independent memos.
///
/// Avoid `super::` in reactive paths: like [`reactive`], they resolve
/// inside the generated module, not at the attribute site. Prefer plain or
/// `crate::` paths.
///
/// # Examples
///
/// ```
/// use rsconnect_macros::{reactive, reactive_derived};
///
/// #[reactive(person, person_derived)]
/// struct Person {
///     name: String,
///     children: Vec<String>,
///     grandchildren: Vec<String>,
/// }
///
/// #[reactive_derived(person_derived, person)]
/// trait PersonDerived {
///     fn descendants_count(&self) -> usize {
///         self.get_children().len() + self.get_grandchildren().len()
///     }
/// }
///
/// fn main() {
///     let person = person::Reactive::new(Person {
///         name: "Nicola Geiger".to_string(),
///         children: vec!["Andrea Geiger".to_string(), "Vanessa Fabrega".to_string()],
///         grandchildren: vec![],
///     });
///
///     assert_eq!(*person.get_descendants_count(), 2);
/// }
/// ```
#[proc_macro_attribute]
pub fn reactive_derived(attr: TokenStream, item: TokenStream) -> TokenStream {
    let attr_reactive_derived =
        parse_macro_input!(attr as attr_reactive_derived::ReactiveDerivedAttr);
    let item_trait = parse_macro_input!(item as ItemTrait);

    reactive_derived::reactive_derived(attr_reactive_derived, item_trait)
        .unwrap_or_else(Error::into_compile_error)
        .into()
}
