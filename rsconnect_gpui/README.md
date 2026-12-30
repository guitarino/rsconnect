# rsconnect_gpui

GPUI bindings for [`rsconnect`](https://github.com/guitarino/rsconnect/tree/main/README.md)'s signals-based reactive state: implement `ReactiveRender` on a view type, and every signal, computed, or reactive struct read inside its render body subscribes the view. When those values change, the view redraws itself. There's no need for manual `cx.notify()` calls.

```rust
use gpui::{div, prelude::*, Context, Window};
use rsconnect_gpui::{ReactiveRender, ReactiveView};
use rsconnect_macros::reactive;

#[reactive(counter)]
struct Counter {
    count: i32,
}

struct CounterView {
    counter: counter::Reactive,
}

impl ReactiveRender for CounterView {
    fn render(
        &mut self,
        _window: &mut Window,
        cx: &mut Context<ReactiveView<Self>>,
    ) -> impl IntoElement {
        div()
            .child(format!("Count: {}", *self.counter.get_count()))
            .child(
                div()
                    .id("increment")
                    .child("Increment")
                    .on_click(cx.listener(|this, _, _, _| {
                        // The write alone re-renders the view.
                        this.counter.change_count(|count| *count += 1);
                    })),
            )
    }
}
```

The view holds the macro-generated handle as a field. The view needs to be wrapped into [`ReactiveView`](https://github.com/guitarino/rsconnect/tree/main/rsconnect_gpui/src/view.rs) to be used as a normal GPUI view:

```rust
fn setup(cx: &mut gpui::App) {
    let view = cx.new(|_| ReactiveView::new(CounterView {
        counter: counter::Reactive::new(Counter { count: 0 }),
    }));
}
```

Hand the resulting `Entity<ReactiveView<V>>` to gpui like any other view. [`ReactiveView<V>`](https://github.com/guitarino/rsconnect/tree/main/rsconnect_gpui/src/view.rs) derefs to your view type, so field access in listener callbacks and in `handle.read` results works directly. Dependencies are re-collected on every render: a branch that stops reading a value stops depending on it, so conditional UI subscribes to exactly what it displays.

## State patterns

`rsconnect` state composes with gpui ownership the way you would expect. Reactive-struct handles are cheap `Rc` clones and own their graph scopes:

- **View-local state:** a `#[reactive]` struct as a field of the view. Its scope disposes when the last handle drops, so view-local state cleans up with the view. Raw signals, tuples, and resources have no scope of their own; [`use_reactive_provider`](#reactive-setup) called at construction gives them entity-scoped disposal.
- **State shared across views:** create one reactive object and clone its handle into every view that renders it. Every subscribed view redraws when the value changes.
- **Window-scoped state:** hold the reactive object in the window's root view; it lives and dies with the window.
- **App-wide state:** a gpui `Global` holding a reactive handle works because both systems are single-threaded.
- **Async state:** [`gpui_resource`](https://github.com/guitarino/rsconnect/tree/main/rsconnect_gpui/src/resource.rs) drives rsconnect's `resource` from gpui's foreground executor; its `value` and `loading` signals re-render views as results arrive.

## Context

gpui does not track which view renders inside which, so record the hierarchy yourself: embed each child as a [`ReactiveChild`](https://github.com/guitarino/rsconnect/tree/main/rsconnect_gpui/src/context.rs) in the parent's render body. The edge exists before the child renders, so you can read context from that descendant on its first frame. Provide a value to the subtree with [`use_provide_context`](https://github.com/guitarino/rsconnect/tree/main/rsconnect_gpui/src/context.rs), and read the nearest provided value of a type in a descendant with [`use_consume`](https://github.com/guitarino/rsconnect/tree/main/rsconnect_gpui/src/context.rs) or [`use_try_consume`](https://github.com/guitarino/rsconnect/tree/main/rsconnect_gpui/src/context.rs):

```rust
use gpui::{div, prelude::*, Context, Window};
use rsconnect_gpui::{ReactiveChild, ReactiveRender, ReactiveView, use_consume, use_provide_context};

#[derive(Clone)]
struct Theme(&'static str);

struct Label;

impl ReactiveRender for Label {
    fn render(
        &mut self,
        _window: &mut Window,
        cx: &mut Context<ReactiveView<Self>>,
    ) -> impl IntoElement {
        // The nearest Theme provided above this component.
        let theme = use_consume::<Theme, _>(cx);
        div().child(format!("theme: {}", theme.0))
    }
}

struct Panel {
    label: ReactiveChild<Label>,
}

impl ReactiveRender for Panel {
    fn render(
        &mut self,
        _window: &mut Window,
        cx: &mut Context<ReactiveView<Self>>,
    ) -> impl IntoElement {
        // Calling this every render stores the latest value for the subtree.
        use_provide_context(Theme("dark"), cx);
        div().child(self.label.clone())
    }
}

fn setup(cx: &mut gpui::App) {
    let label = cx.new(|_| ReactiveView::new(Label));
    // Embedding the label as a ReactiveChild records the hierarchy edge
    // while the panel renders.
    let _panel = cx.new(|_| ReactiveView::new(Panel {
        label: ReactiveChild::new(label),
    }));
}
```

Calling [`use_provide_context`](https://github.com/guitarino/rsconnect/tree/main/rsconnect_gpui/src/context.rs) stores the value under that entity until it releases, so calling it from the render body re-provides the latest value on every render. Read the nearest provided value of a type in a descendant with [`use_consume`](https://github.com/guitarino/rsconnect/tree/main/rsconnect_gpui/src/context.rs): you get the first matching value above the component, and the call panics when no ancestor provided that type. [`use_try_consume`](https://github.com/guitarino/rsconnect/tree/main/rsconnect_gpui/src/context.rs) gives you `None` instead. You never read your own provided context through these calls. Use the value you provided directly.

A plain value does not redraw a descendant: it reads the new value the next time it renders. To redraw descendants when state changes, provide reactive state with [`use_reactive_provider`](#reactive-setup) instead.

Releasing the providing entity removes its context values and disposes its provided state. Reach for context when state belongs to a subtree and threading handles through constructors gets noisy. Clone handles instead when the sharing is flat and every participant already holds one.

Avoid [`link_component`](https://github.com/guitarino/rsconnect/tree/main/rsconnect_gpui/src/context.rs) unless you don't control the render tree: it records edges by hand for children that are plain gpui views or handles composed outside a render body.

## Reactive setup

Read [Context](#context) first: you provide reactive state through the same hierarchy you record there. Call [`use_reactive_provider`](https://github.com/guitarino/rsconnect/tree/main/rsconnect_gpui/src/reactive_setup.rs) in an ancestor to provide a [`ReactiveSetup`](https://github.com/guitarino/rsconnect/tree/main/rsconnect/src/reactive_setup.rs)'s state for the subtree, and read slices of it in a descendant with [`use_reactive_state`](https://github.com/guitarino/rsconnect/tree/main/rsconnect_gpui/src/reactive_setup.rs). Any tracked rsconnect read in the render body subscribes the view, not just the reads inside that call: pull out the state and read individual signals later in the same render and they subscribe too. A write from the provider re-renders every subscribed descendant:

```rust
use gpui::{div, prelude::*, Context, Window};
use rsconnect::ReactiveSetup;
use rsconnect_gpui::{
    ReactiveChild, ReactiveRender, ReactiveView, use_reactive_provider, use_reactive_state,
};
use rsconnect_macros::reactive;

#[reactive(counter)]
struct Counter {
    count: i32,
}

struct CountLabel;

impl ReactiveRender for CountLabel {
    fn render(
        &mut self,
        _window: &mut Window,
        cx: &mut Context<ReactiveView<Self>>,
    ) -> impl IntoElement {
        // Pull out the handle and read it below: any tracked rsconnect read
        // in this render body subscribes the label, inside the call or after
        // it.
        let counter = use_reactive_state(|counter: &counter::Reactive| counter.clone(), cx);
        div().child(format!("Count: {}", *counter.get_count()))
    }
}

struct Panel {
    label: ReactiveChild<CountLabel>,
    counter: counter::Reactive,
}

impl ReactiveRender for Panel {
    fn render(
        &mut self,
        _window: &mut Window,
        cx: &mut Context<ReactiveView<Self>>,
    ) -> impl IntoElement {
        div()
            .child(
                div()
                    .id("increment")
                    .child("Increment")
                    // The write alone re-renders the label.
                    .on_click(cx.listener(|this, _, _, _| {
                        this.counter.change_count(|count| *count += 1);
                    })),
            )
            .child(self.label.clone())
    }
}

fn setup(cx: &mut gpui::App) {
    let setup = ReactiveSetup::new(|| counter::Reactive::new(Counter { count: 0 }));
    let label = cx.new(|_| ReactiveView::new(CountLabel));
    // Provide the state at construction and hold it in the view. Read and
    // write it directly from the panel. Embedding the label as a
    // ReactiveChild records the hierarchy edge while the panel renders.
    let _panel = cx.new(|cx| {
        ReactiveView::new(Panel {
            label: ReactiveChild::new(label),
            counter: use_reactive_provider(&setup, cx),
        })
    });
}
```

Call `use_reactive_provider` while constructing the entity or from its render body. You run the factory once per component and state type, and later calls for that type return clones of the same state. You can provide several different types on one component, each with its own slot. Build the setup outside the render body, wherever you create the entity. Build it inside a render body and the next render disposes the provided state along with that render's scope. Read and write the provided state directly from the component that provided it. When gpui releases the provider, its scope disposes, so a handle you cloned into another view stops working.

## Async resources

[`gpui_resource`](https://github.com/guitarino/rsconnect/tree/main/rsconnect_gpui/src/resource.rs) runs an async fetch on gpui's foreground executor, the main thread where the reactive graph lives, and wires it into rsconnect's `resource`:

```rust
use gpui::{div, prelude::*, Context, ForegroundExecutor, Window};
use rsconnect_gpui::{ReactiveRender, ReactiveView, gpui_resource};
use rsconnect_macros::reactive;

#[reactive(query)]
struct Query {
    user_id: u32,
}

struct UserCard {
    query: query::Reactive,
    user: rsconnect::Resource<String>,
}

impl UserCard {
    fn new(executor: &ForegroundExecutor) -> Self {
        let query = query::Reactive::new(Query { user_id: 1 });
        let user = gpui_resource(executor, {
            let query = query.clone();
            move || {
                let id = *query.get_user_id(); // tracked: a dependency of the resource
                async move { fetch_user(id).await }
            }
        });
        Self { query, user }
    }
}

async fn fetch_user(id: u32) -> String {
    // replace with your real fetch
    format!("user{id}")
}

impl ReactiveRender for UserCard {
    fn render(
        &mut self,
        _window: &mut Window,
        _cx: &mut Context<ReactiveView<Self>>,
    ) -> impl IntoElement {
        match self.user.value.get() {
            Some(name) => div().child(format!("user: {name}")),
            None => div().child("loading"),
        }
    }
}
```

The reads inside the fetch closure become the resource's dependencies: change `user_id` and the in-flight fetch is cancelled and refetched. While a refetch runs, `value` keeps its previous result and `loading` is true; reading either inside a render body redraws the view when they change. Errors are not modeled: make the output a `Result` when a fetch can fail.

A resource belongs to an rsconnect scope and cancels when that scope is disposed. As written above it sits in the root scope and outlives the view; hold it in a `#[reactive]` struct field or an explicit scope you dispose on view release instead. [`resource.rs`](https://github.com/guitarino/rsconnect/tree/main/rsconnect_gpui/src/resource.rs) shows both patterns.

## Side effects

A render body can start side effects with `rsconnect::effect`. The effect tracks the signals it reads and re-runs when they change, without re-rendering the view. It belongs to the current render: the next re-render disposes it before the body runs again, so effects never accumulate.

```rust
use gpui::{div, prelude::*, Context, IntoElement, Window};
use rsconnect::{effect, on_cleanup};
use rsconnect_gpui::{ReactiveRender, ReactiveView};
use rsconnect_macros::reactive;
use std::rc::Rc;

#[reactive(draft)]
struct Draft {
    text: String,
}

struct EditorView {
    draft: draft::Reactive,
    syncs: Rc<std::cell::Cell<usize>>,
}

impl ReactiveRender for EditorView {
    fn render(
        &mut self,
        _window: &mut Window,
        _cx: &mut Context<ReactiveView<Self>>,
    ) -> impl IntoElement {
        let syncs = Rc::clone(&self.syncs);
        let draft = self.draft.clone();
        effect(move || {
            // Tracked: the effect re-runs whenever the draft text changes.
            draft.get_text();
            syncs.set(syncs.get() + 1);
            on_cleanup(move || {
                // Fires before each re-run and once when the effect is disposed.
            });
        });
        div().child(self.draft.get_text().to_string())
    }
}
```

The effect runs immediately when the view first renders, then re-runs on its own dependencies. This is the counterpart of React's `useEffect`, with three differences worth knowing. Dependencies are inferred from the signals the effect reads instead of listed in an array, so a stale list cannot skip an update. Cleanup is registered with `rsconnect::on_cleanup` and fires before every re-run and on disposal, rather than being returned as a teardown function. And the effect runs as part of the render body, immediately, instead of after the commit.

Each re-render replaces the previous effect, so an effect created in the body behaves like one scoped to that render. `rsconnect::on_cleanup` also works directly in the render body, firing when the binding is replaced by a later render or disposed at release; use it for anything the render attaches outside the graph, such as a platform listener.

## Opting out of tracking

- **Per read:** wrap reads in `rsconnect::untrack` (or use `get_untracked`) so they do not subscribe the view.
- **Per effect:** create a nested `rsconnect::effect` inside the render body for side effects; its dependencies re-run it without re-rendering the view. See [Side effects](#side-effects).
- **Per view:** implement gpui's `Render` directly, skipping `ReactiveRender`, for a view with no reactive binding at all.

## Tests

The integration tests in [`tests/`](https://github.com/guitarino/rsconnect/tree/main/rsconnect_gpui/tests) compile into one binary, `00_run_suite`, so gpui builds once for the whole suite. They run under two bootstraps:

- **Headless (default):** `cargo test` runs scenarios under gpui's `TestApp`, the real app, window, layout, and draw pipeline with no display required.
- **Windowed (opt-in):** `RSCONNECT_GPUI_WINDOWED=1 cargo test -p rsconnect_gpui --features windowed-tests -- --test-threads=1` runs them in real windows through gpui's native backend. Both gates are required so plain `cargo test` never touches native code.

## Documentation

The crate docs generated from [`src/lib.rs`](https://github.com/guitarino/rsconnect/tree/main/rsconnect_gpui/src/lib.rs) cover every public item, subscription behavior, and the threading model; `cargo doc -p rsconnect_gpui --open` builds them. This crate is part of the [`rsconnect`](https://github.com/guitarino/rsconnect/tree/main/README.md) workspace.