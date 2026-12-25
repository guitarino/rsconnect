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

- **View-local state:** a `#[reactive]` struct as a field of the view. Its scope disposes when the last handle drops, so view-local state cleans up with the view.
- **State shared across views:** create one reactive object and clone its handle into every view that renders it. Every subscribed view redraws when the value changes.
- **Window-scoped state:** hold the reactive object in the window's root view; it lives and dies with the window.
- **App-wide state:** a gpui `Global` holding a reactive handle works because both systems are single-threaded.
- **Async state:** [`gpui_resource`](https://github.com/guitarino/rsconnect/tree/main/rsconnect_gpui/src/resource.rs) drives rsconnect's `resource` from gpui's foreground executor; its `value` and `loading` signals re-render views as results arrive.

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

The integration tests in [`tests/`](https://github.com/guitarino/rsconnect/tree/main/rsconnect_gpui/tests) run under two bootstraps:

- **Headless (default):** `cargo test` runs scenarios under gpui's `TestApp`, the real app, window, layout, and draw pipeline with no display required.
- **Windowed (opt-in):** `cargo test --features windowed-tests` with `RSCONNECT_GPUI_WINDOWED=1` runs them in real windows through gpui's native backend. Both gates are required so plain `cargo test` never touches native code.

## Documentation

The crate docs generated from [`src/lib.rs`](https://github.com/guitarino/rsconnect/tree/main/rsconnect_gpui/src/lib.rs) cover every public item, subscription behavior, and the threading model; `cargo doc -p rsconnect_gpui --open` builds them. This crate is part of the [`rsconnect`](https://github.com/guitarino/rsconnect/tree/main/README.md) workspace.