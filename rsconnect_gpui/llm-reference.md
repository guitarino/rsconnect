# rsconnect_gpui: LLM reference

GPUI bindings for rsconnect state. Implement `ReactiveRender` on a view type, wrap it in `ReactiveView<V>`, and every signal, computed, or reactive-struct read inside the render body subscribes the view; writes redraw it with no manual `cx.notify()`.

## Facts

- Public surface: `ReactiveView<V>`, trait `ReactiveRender`, `gpui_resource`, `gpui_spawner`. Built against gpui 0.3. Single-threaded like rsconnect: handles are `!Send + !Sync` and everything lives on the main thread.
- Pair with `rsconnect_macros`' `#[reactive]` structs for multi-signal state: field accessors plus scope-managed disposal. Raw signals work too.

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
6. Nothing crosses threads: build reactive state per window or app on the main thread.