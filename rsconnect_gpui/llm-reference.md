# rsconnect_gpui: LLM reference

GPUI bindings for rsconnect state. Implement `ReactiveRender` on a view type, wrap it in `ReactiveView<V>`, and every signal, computed, or reactive-struct read inside the render body subscribes the view; writes redraw it with no manual `cx.notify()`.

## Facts

- Public surface: `ReactiveView<V>`, trait `ReactiveRender`, `gpui_resource`, `gpui_spawner`, the `ReactiveChild` wrapper (records hierarchy edges automatically during renders), and the component context functions `use_provide_context`, `use_consume`, `use_try_consume`, `use_reactive_provider`, `use_reactive_state`. Avoid `link_component` unless you don't control the render tree. Built against gpui 0.3. Single-threaded like rsconnect: handles are `!Send + !Sync` and everything lives on the main thread.
- Pair with `rsconnect_macros`' `#[reactive]` structs for multi-signal state: field accessors plus scope-managed disposal. Raw signals work too; `use_reactive_provider` called at construction gives them entity-scoped disposal. Share state down a component tree with the context functions; share it across unrelated views by cloning handles.

## Complete example

```rust
use gpui::{div, prelude::*, Context, Window};
use rsconnect_gpui::{ReactiveRender, ReactiveView};
use rsconnect_macros::reactive;

#[reactive(counter)]
struct Counter { count: i32 }

struct CounterView { counter: counter::Reactive }

impl ReactiveRender for CounterView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<ReactiveView<Self>>) -> impl IntoElement {
        div()
            .child(format!("Count: {}", *self.counter.get_count()))
            .child(div().id("inc").child("Increment").on_click(cx.listener(|this, _, _, _| {
                this.counter.change_count(|c| *c += 1); // the write alone re-renders
            })))
    }
}

// in app setup:
let entity = cx.new(|_| ReactiveView::new(CounterView {
    counter: counter::Reactive::new(Counter { count: 0 }),
}));
// Entity<ReactiveView<CounterView>> is a normal gpui view; ReactiveView derefs to CounterView
```

## Semantics

- Subscription: every tracked read in the render body subscribes the view. Dependencies are re-collected each render, so a branch that stops reading a value stops depending on it.
- Notification: signal writes (`set`, `change_*`, `update`) notify the wrapper entity; gpui redraws it. No manual notify.
- `ReactiveRender` requires `'static + Sized` (mirrors gpui's `Render`). `ReactiveView<V>` derefs to `V`, so `handle.read(cx)` gives direct field access.

## Context

gpui does not expose who renders inside whom, so you record the hierarchy. Embed each child as `ReactiveChild<V>` (`.child(self.handle.clone())` in the parent's render body): the embedding records the edge while the body runs, before the child renders, so you can read context from that descendant on its first frame. The wrapper derefs to the entity and converts to gpui's element exactly as the bare entity would. Edges persist for the entities' lifetime, and re-embedding or linking again re-parents. Lookups walk upward through the recorded edges, not the live render tree.

- `use_provide_context(value, cx)` stores `value: T: Clone + 'static` under the calling entity until that entity releases. Calling it from the render body re-provides the latest value each render. A plain value does not redraw anyone: a descendant reads the new value on its next render. Provide changing state with `use_reactive_provider` when consumers must redraw on change.
- `use_consume::<T, _>(cx)` returns the nearest ancestor-provided `T`. It panics, naming the type and the fix, when no ancestor provided that type. `use_try_consume` reports absence as `None`. You never read your own provided context through these calls; use the value or state you provided directly.
- Cleanup: releasing an entity removes its registrations, and a lookup stops at a released ancestor, so you never read context through an entity that no longer exists.

Avoid `link_component(&child, &parent)` unless you don't control the render tree: it records edges by hand for children outside the `ReactiveChild` path (plain gpui views, handles composed outside a render body).

## Reactive setup

Read Context first: you provide reactive state through the same hierarchy you record there.

- Call `use_reactive_provider(&setup, cx)` in an ancestor to provide a `ReactiveSetup<S>` once per component and state type. You run the factory once, and later calls for that type return clones of the same state. Call it from a constructor or a render body. Build the setup outside the render tree: build it inside one and the next render disposes the provided state with that render's scope. Sharing one setup across components gives each its own instance. Raw signals, tuples, and resources have no scope of their own. Calling this at construction gives them an entity-scoped scope that lives as long as the view.
- Read and write the returned state directly from the component that provided it. Read slices in a descendant with `use_reactive_state(|state| .., cx)`. Any tracked rsconnect read in the render body subscribes the view, not just the reads inside that call: pull out the state and read it later in the same render and those reads subscribe too. A write re-renders every subscribed view. It panics when no ancestor provided the state type. You can provide several states on one component, each in its own slot by type.
- When gpui releases the provider, its scope disposes and any handle you cloned elsewhere stops working.

## Side effects in the render body

- `rsconnect::effect` created in the body tracks its own reads and re-runs on them without re-rendering the view.
- Effects are replaced per render: the previous one is disposed (its `on_cleanup` callbacks fire) before the new one runs; they never accumulate.
- `rsconnect::on_cleanup` inside an effect fires before each re-run and on disposal. In the render body it fires when the binding is replaced by the next render or disposed at release; use it for platform listeners or observers the render attaches.
- Opt out per read with `rsconnect::untrack`; skip the binding entirely by implementing gpui's `Render` instead.

## Async resources

- `gpui_resource(executor: &ForegroundExecutor, fetch)` wires rsconnect's `resource` to gpui's foreground executor (the main thread, where the graph lives). Get the executor from `cx.foreground_executor()`, cloning if an owned handle is needed.
- Signals read inside the fetch closure become dependencies; a change cancels the in-flight future and refetches. `value: Signal<Option<T>>` keeps the previous result while `loading: Signal<bool>` is true; reading either in a render body re-renders as they arrive.
- A resource lives in its rsconnect scope. Created at the top level of a constructor it sits in the root scope and outlives the view; hold it in a `#[reactive]` struct field or an explicit scope disposed on release.
- `gpui_spawner(executor)` returns the spawner for raw `rsconnect::resource`.

## Gotchas

1. gpui renders `Entity<ReactiveView<V>>`, not `V`; `ReactiveView::new(view)` does the wrapping.
2. Clone reactive handles into closures (`self.counter.clone()`); they are cheap `Rc` clones and keep the graph scope alive.
3. State that must persist across re-renders belongs on the view struct or an outer `Rc<Cell<..>>`; a nested effect is rebuilt fresh on every render, so anything created inside it resets.
4. Reading a resource's `value` or `loading` in the render body is what makes the view reactive to fetch results; without the read nothing redraws.
5. `render` receives `Context<ReactiveView<Self>>`; `cx.listener` callbacks get the deref'd view, so fields are reachable directly.
6. Raw signals created in a view constructor sit in the root scope and outlive the view. Provide them with `use_reactive_provider` at construction, or hold an explicit `rsconnect::scope` disposed from `Context::on_release`, when their lifetime should follow the view.
7. Embedding a `ReactiveChild` in the parent's render body records its edge before the child runs, so you can read context from that descendant on its first frame. Embedding the bare entity records nothing. Link hand-linked children before the first frame that renders them: without an edge, lookups find nothing above the component and `use_consume` panics until the edges exist.
8. Nothing crosses threads: build reactive state per window or app on the main thread.