# rsconnect: LLM reference

Use `rsconnect` to write business logic declaratively, especially for interactive applications. Describe state and the relationships between values once (struct fields, trait methods); the reactive graph tracks dependencies automatically, keeps derived values consistent, and re-runs effects on change. This removes manual invalidation code and the stale-state bugs it causes.

## Facts

- Crates: `rsconnect` (primitives: signals, computeds, effects, scopes, context, async resources) and `rsconnect_macros` (proc macros). Generated code references `rsconnect::*`, so both must be dependencies.
- Reactive setup: `rsconnect::ReactiveSetup` bundles a state factory with scoped mounting (`mount() -> (S, Scope)`; disposing the scope tears down everything the factory built; each mount hangs off the scope ambient at setup construction, normally the root, so an enclosing effect's disposal never purges mounted state). The UI bindings tie that disposal to lifetimes: `rsconnect_freya`'s `use_reactive_provider`/`use_reactive_state` component hooks, and `rsconnect_gpui`'s component context (`ReactiveChild` records the hierarchy automatically during renders; `use_provide_context`/`use_consume`/`use_try_consume` share plain values and `use_reactive_provider`/`use_reactive_state` share mounted state down it).
- GPUI bindings: `rsconnect_gpui` wires rsconnect state into gpui views (render bodies subscribe automatically, no manual notify); its own reference lives at [`rsconnect_gpui/llm-reference.md`](rsconnect_gpui/llm-reference.md).
- Freya bindings: `rsconnect_freya` mirrors rsconnect state into Freya `State` values (register `FREYA_REMOTE` before creating state; tracked reads from renders, effects, and tasks subscribe automatically, no manual notify); its own reference lives at [`rsconnect_freya/llm-reference.md`](rsconnect_freya/llm-reference.md).
- Remotes: `rsconnect::Remote` with `add_remote`/`remove_remote` bridges rsconnect state into another reactive library. Write the remote in your own crate: a `Remote` descriptor (one fn-pointer field per hook) plus storage for the remote signals, your choice (tracked reads forward so the other library's current effect subscribes, untracked reads stay local; `run_action` batches both sides). Exporting the descriptor as a `const` is convenient, not required.
- Engine: wraps `samara-signals` (push-pull propagation, glitch-free updates, memo equality short-circuiting). No samara type appears in rsconnect's public API; the wrapper is swappable. The dependency is stock `samara-signals` from crates.io, with no vendoring or patches; `ReactiveSetup` roots its mounts through samara's public `scoped`, capturing the parent scope at setup construction.
- Single-threaded: every handle is `!Send + !Sync`; each thread has its own independent graph. Misuse (use-after-dispose, borrow conflicts, dependency cycles) panics with explicit messages in debug and release.
- Effects notify synchronously by default; `run_action` batches (depth-counted, only outermost flushes).

## Complete example

```rust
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

let mut b = business::Reactive::new(Business {
    item_price_dollar: 20.0, items_sold: 6, item_cost_dollar: 10.0, items_produced: 10,
});
assert_eq!(*b.get_profit_dollar(), 20.0); // 120 revenue - 100 cost

let handle = effect({ let b = b.clone(); move || println!("{}", *b.get_profit_dollar()) });
// runs immediately: prints 20

run_action(|| {
    b.change_item_price_dollar(|p| *p = 30.0);
    b.change_items_sold(|s| *s = 7);
});
// effect re-runs once: 210 - 100 = 110

handle.dispose();
drop(b); // disposes the object's scope; graph returns to baseline
```

## `#[reactive(module_name, derived_paths...)]` on a struct

- Argument: module ident, then zero or more derived module paths (comma-separated, no trailing comma). Path forms: `path`, `path -> <Generics>`.
- Generates, next to the struct:
  - `mod module_name` with private `ReactiveData` (one `rsconnect::Signal<T>` per field + owned `rsconnect::Scope`; `Drop` disposes it), public `Reactive` (holds `Rc<ReactiveData>`; `Clone` is a reference-count increment only, `downgrade() -> ReactiveWeak`, `Drop`-safe moves, `Box`-stable) and `ReactiveWeak` (`upgrade() -> Option<Reactive>`). Implements `rsconnect::ReactiveSource`.
  - Inside `mod module_name`: `Into<YourStruct> for &Reactive` (`(&x).into()`), a shallow clone into the inert struct: each field value is read out of its signal and cloned, so every field type must be `Clone`; the struct's own where-clause predicates merge into the impl's where clause. Nested reactive fields clone as handles, shared with the original.
  - Inside `mod module_name`: `rsconnect::InertSync<YourStruct> for Reactive`, two-way field syncing with the same per-field `Clone` bounds and where-clause merge as the `Into` impl. `sync_from(&mut self, &YourStruct)` pushes each inert field value into its signal, batched in `run_action` so effects flush once with one consistent state; `sync_to(&self, &mut YourStruct)` reads each value back out and notifies nothing. Only existing signals are read/written; no graph nodes are added. Nested reactive fields sync as shared handles.
  - Inside `mod module_name`: `rsconnect::Observe for Reactive`, whose `observe_all(&self)` performs a tracked read of every field's signal, so the active effect subscribes to the whole object; no field bounds required. Pair it with `sync_to`/`Into` to save or sync whole objects whenever any field changes. Nested reactive fields are observed as handles: swapping one re-runs the effect, changes inside one do not.
  - On `Reactive`: `new(init: YourStruct) -> Self`; per field `get_<field>(&self) -> SignalReadGuard<'_, T>`, `change_<field>(&mut self, F: Fn(&mut T)) -> &mut Self` (chainable), and `get_mut_<field>(&self) -> ReactiveBorrowGuard<T>` (`.into_borrow()` gives the nested object's borrow type for direct nested-field mutation when the field is itself a reactive struct); per wired derived path `derived_<last_segment>(&self) -> &path::Struct<...>`; construction wires derived structs after the reactive object.
- Accessor visibility equals field visibility: make fields `pub` for cross-module access.
- Struct generics are carried through everything generated.
- Field types need `'static`; `change_*` mutates in place via `&mut T`, so no `Clone` needed.

## `#[reactive_derived(derived_module_name, reactive_paths...)]` on a trait

- Trait constraints: functions only; exactly one `&self` parameter (no mut, no type annotation); concrete return type (no `impl Trait`); default body required.
- Argument: module ident, then one or more reactive paths. Path forms: `path`; `path -> <Generics>` (restates the reactive's generic params); `path -> <Generics> -> <PassedGenerics>` (passes args to associated types).
- Generates:
  - The trait redefined with `get_<fn>(&self) -> rsconnect::ComputedRef<'_, R>` per method, implemented on every listed reactive path.
  - `mod derived_module_name` with `Struct` (one `rsconnect::Computed` memo per method + owned scope, `Drop` disposes) and private bridge traits (`Calculation`, `ReturnedTypes`). Memos capture weak handles via `ReactiveSource`.
  - Multiple reactive structs may list the same derived trait; instances are independent.
- Memo bodies (the original defaults) may call field getters, other derived getters (same or other modules), and nested reactive struct getters.

## Naming conventions

| You write | Generated |
|---|---|
| struct field `foo` | `get_foo() -> SignalReadGuard<'_, T>`, `change_foo(\|&mut T\|) -> &mut Self` (chainable) |
| struct field `foo` (nested reactive) | `get_mut_foo() -> ReactiveBorrowGuard<T>`; `.into_borrow()` gives the nested object's borrow type with its change methods |
| trait method `foo` | `get_foo() -> ComputedRef<'_, R>` (memo) |
| `#[reactive(m, d)]` | module `m::Reactive`, accessor `derived_d()` |
| `#[reactive_derived(d, r)]` | module `d::Struct`, trait getters on `r::Reactive` |

Deref guards to read values: `*x.get_foo()` yields the value itself; method calls resolve through the guard automatically (`x.get_children().len()`, no `*` needed).

## rsconnect primitives

Signals: `signal(initial: T) -> Signal<T>` (Copy handle). Methods: `get() -> T` (tracked, clones, needs `T: Clone + 'static`), `read()`/`peek()` -> `SignalReadGuard` (tracked borrow / borrow-check without tracking; deref to `T`), `get_untracked() -> T`, `set(T)`, `set_silent(T)` (no notification; dependents stay stale), `update(|&mut T|)` (in-place + notify), `with(|&T| -> O) -> O` (callback borrow, tracked, no clone), `with_untracked(|&T| -> O) -> O` (callback borrow, untracked, no clone), `write() -> SignalWriteGuard` (notify on drop), `toggle()` (bool), `track()`, `exists()`, `key() -> NodeKey`, `created_at() -> Location`. Temporary guards release at statement end; a guard bound to a local holds the borrow until scope end and blocks writes meanwhile (panics).

Derived: `memo(getter: Fn() -> T) -> Computed<T>` (needs `T: PartialEq`; lazy; propagates only when result changes) and `computed(getter: Fn(Option<T>) -> T)` (gets previous value; no equality check). `Computed<T>` (Copy): `read()`/`peek() -> ComputedRef<'_, T>` (tracked/untracked borrow view; nameable, no heap allocation, derefs to `T`; while a guard is held the computed cannot recompute; drop it before changing a dependency), `get() -> T` (tracked, clones), `get_untracked() -> T`, `with(|&T| -> O)`/`with_untracked(|&T| -> O)` (callback borrows), `track()`, `exists()`, `key()`, `created_at()`. Tracking is dynamic per evaluation: branches stop depending on values they no longer read. `Readable` trait (implemented by `Signal` and `Computed`): `get`/`get_untracked`/`track`/`with`/`with_untracked` over `impl Readable<Value = T>` when a function accepts either kind of source.

Effects: `effect(F: FnMut() + 'static) -> Effect` (runs immediately, tracks reads, re-runs on change; Copy; `dispose()`, `key()`). Effects own what they create: nested effects are disposed after each run and rebuilt on the next. `effect_recursive` cascades to fixpoint when the body writes signals it depends on. `Effect::enter_context()` for manual tracking contexts.

Batching: `run_action(f) -> R` (batch + return closure result; preferred), `batch(f) -> R` (same, but restores the batch depth even on panic), `start_batch()`/`end_batch()` (manual pair; a panic leaves the batch open). Nested actions compose; only the outermost flushes. Writing one signal inside another's update closure without batching panics (mid-write reads); `run_action` fixes it.

Tracking control: `untrack(f) -> R` (no dependency tracking; current scope preserved), `trigger(f)` (run immediately as tracked operation), `current_effect() -> Option<Effect>`.

Scopes: `scope(f) -> Scope` (owns everything created during `f`; `dispose()` cascades to nested scopes/effects), `scope_with(f) -> (T, Scope)` (returns `f`'s result too), `scoped(f) -> impl Fn(T) -> (U, Scope)` (fresh child scope per call; parent captured at `scoped` call time). `Scope`: `dispose()`, `run(f)`, `new(NodeKey)`, `key()`; Copy, Eq/Ord/Hash. `current_scope()` (innermost executing scope; root outside any context), `root_scope()`, `cleanup()` (run pending cleanup). `on_cleanup(f)`: fires at end of current execution session (scope: on dispose, reverse registration order; effect: end of each run and on dispose; nested: deepest first). Panics outside any reactive scope. Callbacks must be safe at thread exit: undisposed graphs get a full cleanup when their thread ends, while the system is still alive.

Reactive setup: `ReactiveSetup::new(create: Fn() -> S) -> ReactiveSetup<S>` bundles a state factory (needs `S: 'static`; `Clone` shares the factory, so one bundle hands out many independent instances). `mount(&self) -> (S, Scope)` runs the factory inside a fresh scope that owns everything it built (signals, computeds, effects, nested scopes, resources); `Scope::dispose` tears the state and its graph down. Each mount creates its scope under the parent recorded when the setup was constructed (samara's public `scoped`, captured in `new`; normally the root outside any tracking context), so an enclosing effect's disposal never purges mounted state. Construct the setup outside effect bodies, and mount on the thread that built it. The UI bindings wire the disposal to component/entity lifetimes: `rsconnect_freya`'s `use_reactive_provider` (component owns the state, provides it through Freya context, disposes on unmount) and `use_reactive_state` (descendants read slices of it); `rsconnect_gpui`'s component context functions (`use_reactive_provider` mounts state scoped to the providing entity and disposes it on release; see `rsconnect_gpui/llm-reference.md`).

Context: `provide_context<T: 'static>(T)` (one value per type in current scope; re-provide overwrites; child scopes see it), `use_context<T: 'static + Clone>() -> Option<T>` (walks parents), `has_context<T>() -> bool` (self or parents), `has_local_context<T>() -> bool` (self only).

Async: `resource(spawner: Fn(ScopedTask), func: Fn() -> Fut) -> Resource<T>` (Copy; closure runs synchronously per fetch; signals read inside become deps; dep change or scope disposal cancels the in-flight future and refetches; fields `value: Signal<Option<T>>`, `loading: Signal<bool>`; `value` keeps previous result while refetching; errors unmodeled, make `T` a `Result`). The spawner decides how the fetch future is driven: any single-threaded executor, or inline via `futures::executor::block_on` (wrap `resource` in a helper when the app uses one runtime). `scoped_future(future) -> ScopedFuture<F>`: future bound to the current scope (scope restored across `.await` points; cancels to `None` on scope disposal or enclosing-effect re-run); `ScopedTask` is the type-erased unit future handed to spawners. No built-in executor: drive futures from any runtime running local futures (e.g. `tokio::task::spawn_local`, `futures::executor::block_on`).

Introspection: `count() -> (usize, usize)` ((nodes, links); assert baseline after drops to verify disposal), `serialize() -> String` (JSON graph; debug includes kinds + creation locations; needs the `serde` feature), `NodeKey`/`LinkKey` (opaque IDs, thread-local graph scope only; `LinkKey` has no default value), `Location` (debug creation location; unit in release), `ReactiveSource` (weak bridge: `downgrade()`/`from_weak()`; implemented by every generated `Reactive`; memos use weak handles so the graph never keeps an object alive).

## Remotes

Bridge rsconnect state into another reactive library. `add_remote(Remote)` registers one for the current thread; `remove_remote(Remote)` unregisters and tears down its remote signals immediately. While registered: signal/computed creation gives the node a remote signal (`create_signal`), tracked reads forward so the remote's current effect subscribes (`read_signal`), disposal drops the remote signal (`remove_signal`). Untracked reads (`peek`/`get_untracked`/`with_untracked`) do NOT forward. `untrack` and `run_action` chain through every remote; `run_action` batches both sides (flush once). `start_batch`/`end_batch` do not chain (use `run_action`/`batch`).

`Remote` describes your bridge: one fn-pointer field per hook, no data fields (the remote lib keeps per-node state and teardown): `create_signal`/`read_signal`/`remove_signal: fn(NodeKey)`, `untrack`/`run_action: fn(&dyn Fn())`, `on_remote_cleanup: fn()`. Register before creating state (nodes created earlier get no remote signal). Registration is per thread. A thread-local `HashMap<NodeKey, (Signal, Scope)>` is a workable layout for a single-threaded graph: build each remote signal outside the map borrow, and drive it with an rsconnect effect that does `read_signal_by_key(key)` plus an untracked write, so the node's own dependencies stay in rsconnect. If you do use thread-locals, write hooks re-entrancy-safe (build outside the borrow; remove entries before disposing them) and reach them with `try_with`, since teardown can run after they are gone. Gate `read_signal` on `current_effect().is_some()` so reads made by rsconnect's own effects never subscribe the surrounding effect of the other library. `remove_remote` matches remotes by their `read_signal` pointer, so distinct pointers mean distinct remotes. `add_remote_with_options(remote, RemoteOptions { scheduler })` attaches a `RemoteScheduler` so you customize when the remote's effects run: each write to a remote signal (including the end-of-action flush of `run_action`) goes to `scheduler.schedule(Box<dyn Fn()>)`, and the scheduler picks the moment (end of frame, drained queue, executor tick). Closures run on the registering thread, once each; do not add/remove remotes from inside `schedule` or a closure. If one signal changed several times before the drain, each queued write runs its effects separately and the same effects may re-run multiple times with the same final state; wrap the drain in `rsconnect::run_action` to batch those writes so each effect runs once. `None`, or plain `add_remote`, writes remote signals immediately. `with_remote_options(&remote, fun)` reads a registration's options.

## Gotchas

1. Read with `*x.get_foo()` (deref the guard); `change_foo` needs `&mut` on the reactive handle and returns `&mut Self`, so changes chain.
2. Clone the reactive struct inside the effect's setup block (`effect({ let x = x.clone(); move || ... })`); the effect keeps the object alive by design.
3. Nested-reactive mutation has two forms: the `change_<field>` closure must be wrapped in `run_action` (unbatched nested writes panic on mid-write reads), while `get_mut_<field>().into_borrow().change_...()` notifies directly with no batching. Multi-write batches go in `run_action` too.
4. Dropping the last `Reactive` reference disposes its scope and nested graph; `rsconnect::count()` verifies return to baseline.
5. `memo` propagates only on actual change (`PartialEq`); `computed` always propagates and receives the previous value.
6. `set_silent` overwrites without notifying: dependents keep stale values until something else invalidates them.
7. Effects run on creation; their cleanup callbacks fire before each re-run and on dispose (LIFO within a scope, deepest scope first across nesting).
8. `on_cleanup` outside any scope/effect panics.
9. One context value per type; `use_context` requires `Clone` and walks parents.
10. `pub` fields are required for accessors used from other modules (visibility propagates to generated methods).
11. Generic structs/traits need generics restated on the attributes (`-> <...>` forms); see the repo's integration tests for full forms.
12. Handles never cross threads (`!Send + !Sync`); rebuild reactive state per thread.
13. Avoid `super::` in attribute paths (`#[reactive]` derived paths and `#[reactive_derived]` reactive paths): generated code lives inside a new module, so `super::` resolves there rather than at the attribute site. Use plain or `crate::` paths.
14. `(&x).into()` shallow-clones into the inert struct: field values copy out at conversion time (each field type must be `Clone`), later changes stay out, and a nested reactive field stays a shared handle on both sides.
15. `sync_from`/`sync_to` (from `rsconnect::InertSync`) overwrite every field in one direction, with no per-field merging. Sync a whole direction at once; the impl carries the same bounds and where-clause predicates as the `Into` conversion. `sync_from` batches in `run_action` (effects flush once, no half-synced observations); `sync_to` reads only and notifies nothing.
16. `observe_all` (from `rsconnect::Observe`) subscribes the active effect to every own-field signal of one object instance; a nested reactive field is observed only as a handle, so changes inside it do not re-run the parent's effect.
17. `ReactiveSetup::mount()` returns `(state, scope)`: dispose the scope to tear down everything the factory built, and handles cloned out of mounted state die with it. `rsconnect::count()` verifies the graph returns to baseline after disposal.