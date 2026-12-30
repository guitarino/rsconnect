//! Component context, the signature tour. Parents create their children
//! inside their construction closures and embed them as [`ReactiveChild`]
//! values, so every hierarchy edge records itself during renders with no
//! `link_component` call: nearest provider wins, a component never sees its
//! own context, the reactive provider mounts once per component and its writes
//! re-render subscribers, and the mount disposes with the entity. The last
//! scenario is the deliberate contrast: children created the same way but
//! embedded as bare entities record no edges, so they find no ancestors until
//! `link_component` connects them by hand.

use crate::common;

use common::{ScenarioFuture, close_and_quit, force_frame, yield_to_platform};
use gpui::{
    AnyWindowHandle, AsyncApp, Context, Entity, Window, WindowOptions, div, prelude::*, rgb,
};
use rsconnect::{ReactiveSetup, Signal, signal};
use rsconnect_gpui::{
    ReactiveChild, ReactiveRender, ReactiveView, link_component, use_consume, use_provide_context,
    use_reactive_provider, use_reactive_state, use_try_consume,
};
use rsconnect_macros::reactive;
use std::cell::{Cell, RefCell};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::rc::Rc;
use std::time::Duration;

// ---- Scenario A: plain context, nearest provider wins ----

#[derive(Clone)]
struct Theme(&'static str);

struct ThemedLabel {
    seen: Rc<RefCell<Option<String>>>,
    render_count: Rc<Cell<usize>>,
}

impl ReactiveRender for ThemedLabel {
    fn render(
        &mut self,
        _window: &mut Window,
        cx: &mut Context<ReactiveView<Self>>,
    ) -> impl IntoElement {
        let seen = use_consume::<Theme, _>(cx).0.to_string();
        *self.seen.borrow_mut() = Some(seen.clone());
        self.render_count.set(self.render_count.get() + 1);
        div()
            .text_color(rgb(0xe0e0e0))
            .child(format!("label sees: {seen}"))
    }
}

struct Middle {
    label: ReactiveChild<ThemedLabel>,
}

impl Middle {
    /// The middle creates its own label inside its construction closure.
    fn new(cx: &mut Context<ReactiveView<Self>>, handles: &ThemeHandles) -> Self {
        let label = cx.new(|_| {
            ReactiveView::new(ThemedLabel {
                seen: Rc::clone(&handles.seen),
                render_count: Rc::clone(&handles.render_count),
            })
        });
        Self {
            label: ReactiveChild::new(label),
        }
    }
}

impl ReactiveRender for Middle {
    fn render(
        &mut self,
        _window: &mut Window,
        cx: &mut Context<ReactiveView<Self>>,
    ) -> impl IntoElement {
        use_provide_context(Theme("middle"), cx);
        div().child(self.label.clone())
    }
}

struct Outer {
    middle: ReactiveChild<Middle>,
    self_seen: Rc<RefCell<Option<String>>>,
}

impl Outer {
    /// The outer creates its middle (which creates the label) inside its own
    /// construction closure.
    fn new(cx: &mut Context<ReactiveView<Self>>, handles: &ThemeHandles) -> Self {
        let middle = cx.new(|cx| ReactiveView::new(Middle::new(cx, handles)));
        Self {
            middle: ReactiveChild::new(middle),
            self_seen: Rc::clone(&handles.self_seen),
        }
    }
}

impl ReactiveRender for Outer {
    fn render(
        &mut self,
        _window: &mut Window,
        cx: &mut Context<ReactiveView<Self>>,
    ) -> impl IntoElement {
        use_provide_context(Theme("outer"), cx);
        // A component never sees the context it provides itself.
        *self.self_seen.borrow_mut() =
            use_try_consume::<Theme, _>(cx).map(|theme| theme.0.to_string());
        div()
            .size_full()
            .bg(rgb(0x1e1e1e))
            .child(format!(
                "outer try-consumes its own context: {:?}",
                self.self_seen.borrow()
            ))
            .child(self.middle.clone())
    }
}

struct ThemeHandles {
    seen: Rc<RefCell<Option<String>>>,
    self_seen: Rc<RefCell<Option<String>>>,
    render_count: Rc<Cell<usize>>,
}

fn nearest_provider_scenario(cx: &mut AsyncApp) -> ScenarioFuture<'_> {
    Box::pin(async move {
        let handles = Rc::new(ThemeHandles {
            seen: Rc::new(RefCell::new(None)),
            self_seen: Rc::new(RefCell::new(None)),
            render_count: Rc::new(Cell::new(0usize)),
        });
        let opening = cx.open_window(WindowOptions::default(), {
            let handles = Rc::clone(&handles);
            move |_window, ctx| {
                // No link_component calls: each edge recorded itself while its
                // parent rendered the ReactiveChild wrapper.
                ctx.new(|cx| ReactiveView::new(Outer::new(cx, &handles)))
            }
        });
        let handle = opening
            .await
            .map_err(|err| format!("opening the window failed: {err}"))?;
        let any_handle = AnyWindowHandle::from(handle);

        yield_to_platform(cx, Duration::from_millis(600)).await;
        force_frame(cx, &any_handle)?;

        if handles.render_count.get() < 1 {
            return Err("the consuming view never rendered".to_string());
        }
        match handles.seen.borrow().clone() {
            Some(theme) if theme == "middle" => {}
            other => {
                return Err(format!(
                    "the label must read the nearest provider (middle), got {other:?}"
                ));
            }
        }
        if handles.self_seen.borrow().is_some() {
            return Err("the providing component must not see its own context".to_string());
        }

        yield_to_platform(cx, Duration::from_millis(200)).await;
        close_and_quit(cx, &handle)
    })
}

// ---- Scenario B: reactive provider lifecycle ----

#[reactive(counter)]
struct Counter {
    count: i32,
}

struct ProviderView {
    setup: ReactiveSetup<counter::Reactive>,
    consumer: ReactiveChild<ConsumerView>,
    mounted: Rc<RefCell<Option<counter::Reactive>>>,
    render_count: Rc<Cell<usize>>,
}

impl ProviderView {
    /// The provider creates its own consumer and its own reactive state, both
    /// inside its construction closure.
    fn new(cx: &mut Context<ReactiveView<Self>>, handles: &ProviderHandles) -> Self {
        let consumer = cx.new(|_| {
            ReactiveView::new(ConsumerView {
                count_seen: Rc::clone(&handles.count_seen),
                render_count: Rc::clone(&handles.consumer_renders),
            })
        });
        let setup = ReactiveSetup::new({
            let factory_runs = Rc::clone(&handles.factory_runs);
            move || {
                factory_runs.set(factory_runs.get() + 1);
                counter::Reactive::new(Counter { count: 0 })
            }
        });
        Self {
            setup,
            consumer: ReactiveChild::new(consumer),
            mounted: Rc::clone(&handles.mounted),
            render_count: Rc::clone(&handles.provider_renders),
        }
    }
}

impl ReactiveRender for ProviderView {
    fn render(
        &mut self,
        _window: &mut Window,
        cx: &mut Context<ReactiveView<Self>>,
    ) -> impl IntoElement {
        let counter = use_reactive_provider(&self.setup, cx);
        if self.mounted.borrow().is_none() {
            *self.mounted.borrow_mut() = Some(counter.clone());
        }
        self.render_count.set(self.render_count.get() + 1);
        div()
            .size_full()
            .bg(rgb(0x1e1e1e))
            .text_color(rgb(0xe0e0e0))
            .child(format!("Count: {}", *counter.get_count()))
            .child(self.consumer.clone())
    }
}

struct ConsumerView {
    count_seen: Rc<RefCell<Option<i32>>>,
    render_count: Rc<Cell<usize>>,
}

impl ReactiveRender for ConsumerView {
    fn render(
        &mut self,
        _window: &mut Window,
        cx: &mut Context<ReactiveView<Self>>,
    ) -> impl IntoElement {
        let count = use_reactive_state(|counter: &counter::Reactive| *counter.get_count(), cx);
        *self.count_seen.borrow_mut() = Some(count);
        self.render_count.set(self.render_count.get() + 1);
        div().text_color(rgb(0xe0e0e0))
    }
}

struct ProviderHandles {
    factory_runs: Rc<Cell<usize>>,
    mounted: Rc<RefCell<Option<counter::Reactive>>>,
    count_seen: Rc<RefCell<Option<i32>>>,
    consumer_renders: Rc<Cell<usize>>,
    provider_renders: Rc<Cell<usize>>,
}

fn reactive_provider_scenario(cx: &mut AsyncApp) -> ScenarioFuture<'_> {
    Box::pin(async move {
        let baseline = rsconnect::count();
        let handles = Rc::new(ProviderHandles {
            factory_runs: Rc::new(Cell::new(0usize)),
            mounted: Rc::new(RefCell::new(None)),
            count_seen: Rc::new(RefCell::new(None)),
            consumer_renders: Rc::new(Cell::new(0usize)),
            provider_renders: Rc::new(Cell::new(0usize)),
        });
        let opening = cx.open_window(WindowOptions::default(), {
            let handles = Rc::clone(&handles);
            move |_window, ctx| ctx.new(|cx| ReactiveView::new(ProviderView::new(cx, &handles)))
        });
        let handle = opening
            .await
            .map_err(|err| format!("opening the window failed: {err}"))?;
        let any_handle = AnyWindowHandle::from(handle);

        yield_to_platform(cx, Duration::from_millis(600)).await;
        force_frame(cx, &any_handle)?;

        if handles.provider_renders.get() < 1 || handles.consumer_renders.get() < 1 {
            return Err("the provider or the consumer never rendered".to_string());
        }
        if handles.factory_runs.get() != 1 {
            return Err(format!(
                "the factory must run once per component, ran {} time(s)",
                handles.factory_runs.get()
            ));
        }
        if *handles.count_seen.borrow() != Some(0) {
            return Err("the consumer must read the mounted initial state".to_string());
        }

        // Write through the mounted state: the consumer reads it inside its
        // render body, so the write must re-render it.
        let mut counter = handles
            .mounted
            .borrow()
            .clone()
            .ok_or_else(|| "the provider never stored the mounted state".to_string())?;
        counter.change_count(|count| *count = 5);

        force_frame(cx, &any_handle)?;
        if handles.consumer_renders.get() < 2 {
            return Err("the write did not re-render the consumer".to_string());
        }
        if *handles.count_seen.borrow() != Some(5) {
            return Err(format!(
                "the consumer must read the written value, saw {:?}",
                handles.count_seen.borrow()
            ));
        }
        if handles.factory_runs.get() != 1 {
            return Err(format!(
                "the factory must not re-run across renders, ran {} time(s)",
                handles.factory_runs.get()
            ));
        }

        // The consumer's clone outlives the window on purpose: the graph may
        // only return to baseline through the mount scope's disposal at
        // release, which is what this check proves.
        yield_to_platform(cx, Duration::from_millis(600)).await;
        close_and_quit(cx, &handle)?;

        let after = rsconnect::count();
        if after != baseline {
            return Err(format!(
                "graph did not return to baseline after the view was released: \
                 baseline {baseline:?}, after {after:?}"
            ));
        }
        Ok(())
    })
}

// ---- Scenario C: bare embedding records nothing, and linking after the fact ----

struct Orphan {
    ping: Signal<i32>,
    try_seen: Rc<RefCell<Option<String>>>,
    panic_seen: Rc<RefCell<Option<String>>>,
    reactive_panic_seen: Rc<RefCell<Option<String>>>,
    render_count: Rc<Cell<usize>>,
}

impl ReactiveRender for Orphan {
    fn render(
        &mut self,
        _window: &mut Window,
        cx: &mut Context<ReactiveView<Self>>,
    ) -> impl IntoElement {
        let _ping = self.ping.get();
        *self.try_seen.borrow_mut() =
            use_try_consume::<Theme, _>(cx).map(|theme| theme.0.to_string());

        let consumed = catch_unwind(AssertUnwindSafe(|| use_consume::<Theme, _>(cx)));
        if let Err(payload) = consumed {
            *self.panic_seen.borrow_mut() = Some(
                payload
                    .downcast_ref::<String>()
                    .cloned()
                    .unwrap_or_else(|| "panic payload was not a String".to_string()),
            );
        }

        let reacted = catch_unwind(AssertUnwindSafe(|| {
            use_reactive_state(|counter: &counter::Reactive| *counter.get_count(), cx)
        }));
        if let Err(payload) = reacted {
            *self.reactive_panic_seen.borrow_mut() = Some(
                payload
                    .downcast_ref::<String>()
                    .cloned()
                    .unwrap_or_else(|| "panic payload was not a String".to_string()),
            );
        }

        self.render_count.set(self.render_count.get() + 1);
        div().text_color(rgb(0xe0e0e0)).child(format!(
            "orphan sees: {:?}, use_consume panicked: {}, reactive read panicked: {}",
            *self.try_seen.borrow(),
            self.panic_seen.borrow().is_some(),
            self.reactive_panic_seen.borrow().is_some()
        ))
    }
}

struct TagProvider;

impl ReactiveRender for TagProvider {
    fn render(
        &mut self,
        _window: &mut Window,
        cx: &mut Context<ReactiveView<Self>>,
    ) -> impl IntoElement {
        use_provide_context(Theme("linked"), cx);
        div().text_color(rgb(0xe0e0e0)).child("provider: linked")
    }
}

struct OrphanHost {
    // Bare entities on purpose: embedding these as plain `Entity` handles
    // records no hierarchy edges, which is what this scenario proves.
    orphan: Entity<ReactiveView<Orphan>>,
    provider: Entity<ReactiveView<TagProvider>>,
}

impl OrphanHost {
    /// The host creates both children inside its construction closure, the
    /// same way scenarios A and B do; the difference is only how they are
    /// embedded below.
    fn new(cx: &mut Context<ReactiveView<Self>>, handles: &OrphanHandles) -> Self {
        let orphan = cx.new(|_| {
            ReactiveView::new(Orphan {
                ping: handles.ping,
                try_seen: Rc::clone(&handles.try_seen),
                panic_seen: Rc::clone(&handles.panic_seen),
                reactive_panic_seen: Rc::clone(&handles.reactive_panic_seen),
                render_count: Rc::clone(&handles.render_count),
            })
        });
        let provider = cx.new(|_| ReactiveView::new(TagProvider));
        Self { orphan, provider }
    }
}

impl ReactiveRender for OrphanHost {
    fn render(
        &mut self,
        _window: &mut Window,
        _cx: &mut Context<ReactiveView<Self>>,
    ) -> impl IntoElement {
        div()
            .size_full()
            .bg(rgb(0x1e1e1e))
            .child(self.orphan.clone())
            .child(self.provider.clone())
    }
}

struct OrphanHandles {
    ping: Signal<i32>,
    try_seen: Rc<RefCell<Option<String>>>,
    panic_seen: Rc<RefCell<Option<String>>>,
    reactive_panic_seen: Rc<RefCell<Option<String>>>,
    render_count: Rc<Cell<usize>>,
}

fn orphan_scenario(cx: &mut AsyncApp) -> ScenarioFuture<'_> {
    Box::pin(async move {
        let handles = Rc::new(OrphanHandles {
            ping: signal(0),
            try_seen: Rc::new(RefCell::new(None)),
            panic_seen: Rc::new(RefCell::new(None)),
            reactive_panic_seen: Rc::new(RefCell::new(None)),
            render_count: Rc::new(Cell::new(0usize)),
        });
        let opening = cx.open_window(WindowOptions::default(), {
            let handles = Rc::clone(&handles);
            move |_window, ctx| ctx.new(|cx| ReactiveView::new(OrphanHost::new(cx, &handles)))
        });
        let handle = opening
            .await
            .map_err(|err| format!("opening the window failed: {err}"))?;
        let any_handle = AnyWindowHandle::from(handle);

        yield_to_platform(cx, Duration::from_millis(600)).await;
        force_frame(cx, &any_handle)?;

        if handles.render_count.get() < 1 {
            return Err("the orphan view never rendered".to_string());
        }
        if handles.try_seen.borrow().is_some() {
            return Err("a bare-embedded component must find no ancestors".to_string());
        }
        let panic_message = handles.panic_seen.borrow().clone().ok_or_else(|| {
            "use_consume must panic when no ancestor provides the type".to_string()
        })?;
        if !panic_message.contains("Theme")
            || !panic_message.contains("ReactiveChild")
            || !panic_message.contains("link_component")
        {
            return Err(format!(
                "the panic message must name the type and both fixes, got: {panic_message}"
            ));
        }
        let reactive_panic = handles
            .reactive_panic_seen
            .borrow()
            .clone()
            .ok_or_else(|| {
                "use_reactive_state must panic when no ancestor provides the state".to_string()
            })?;
        if !reactive_panic.contains("counter")
            || !reactive_panic.contains("ReactiveChild")
            || !reactive_panic.contains("link_component")
        {
            return Err(format!(
                "the reactive panic message must name the state type and both fixes, got: {reactive_panic}"
            ));
        }

        // Link the orphan under the live provider after the fact, then dirty
        // it: the next render must find the provider's value.
        let (orphan_handle, provider_handle) = cx
            .update(|cx| {
                handle
                    .read(cx)
                    .map(|host| (host.orphan.clone(), host.provider.clone()))
            })
            .ok()
            .ok_or_else(|| "no root view to read from".to_string())?;
        link_component(&orphan_handle, &provider_handle);

        handles.ping.set(1);
        force_frame(cx, &any_handle)?;
        if handles.render_count.get() < 2 {
            return Err("the write did not re-render the orphan".to_string());
        }
        match handles.try_seen.borrow().clone() {
            Some(theme) if theme == "linked" => {}
            other => {
                return Err(format!(
                    "after linking, the orphan must read the provider's value, got {other:?}"
                ));
            }
        }

        yield_to_platform(cx, Duration::from_millis(200)).await;
        close_and_quit(cx, &handle)
    })
}

#[test]
fn nearest_provider_wins_and_self_is_invisible() {
    common::run_gui_test(nearest_provider_scenario);
}

#[test]
fn reactive_provider_mounts_once_and_disposes_with_the_entity() {
    common::run_gui_test(reactive_provider_scenario);
}

#[test]
fn orphans_find_nothing_until_linked() {
    common::run_gui_test(orphan_scenario);
}
