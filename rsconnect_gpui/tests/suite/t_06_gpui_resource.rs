use crate::common;

use common::{ScenarioFuture, close_and_quit, force_frame, yield_to_platform};
use gpui::{AnyWindowHandle, AsyncApp, Context, Window, WindowOptions, div, prelude::*, rgb};
use rsconnect::{Resource, signal};
use rsconnect_gpui::{ReactiveRender, ReactiveView, gpui_resource};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

struct ResourceCard {
    user: Resource<String>,
}

impl ReactiveRender for ResourceCard {
    fn render(
        &mut self,
        _window: &mut Window,
        _cx: &mut Context<ReactiveView<Self>>,
    ) -> impl IntoElement {
        let text = match self.user.value.get() {
            Some(value) => value.clone(),
            None => "loading...".to_string(),
        };
        div()
            .size_full()
            .bg(rgb(0x1e1e1e))
            .text_color(rgb(0xe0e0e0))
            .child(text)
    }
}

fn resource_scenario(cx: &mut AsyncApp) -> ScenarioFuture<'_> {
    Box::pin(async move {
        let executor = cx.foreground_executor().clone();

        let fetches = Arc::new(AtomicUsize::new(0));
        let user_id = signal(1);

        let user: Resource<String> = gpui_resource(&executor, {
            let fetches = Arc::clone(&fetches);
            move || {
                let id = user_id.get();
                fetches.fetch_add(1, Ordering::SeqCst);
                async move { format!("user{id}") }
            }
        });

        let opening = cx.open_window(WindowOptions::default(), move |_window, ctx| {
            ctx.new(|_| ReactiveView::new(ResourceCard { user }))
        });
        let handle = opening
            .await
            .map_err(|err| format!("opening the window failed: {err}"))?;
        let any_handle = AnyWindowHandle::from(handle);

        force_frame(cx, &any_handle)?;
        yield_to_platform(cx, Duration::from_millis(600)).await;
        if fetches.load(Ordering::SeqCst) != 1 {
            return Err(format!(
                "the first fetch should complete through the gpui executor: expected 1 fetch, got {}",
                fetches.load(Ordering::SeqCst)
            ));
        }
        if user.value.get() != Some("user1".to_string()) {
            return Err("the first fetch should settle the resource value".to_string());
        }
        if user.loading.get() {
            return Err("loading should be false once the fetch completed".to_string());
        }

        user_id.set(2);
        yield_to_platform(cx, Duration::from_millis(600)).await;
        cx.foreground_executor().spawn(async move {}).await;
        force_frame(cx, &any_handle)?;
        if fetches.load(Ordering::SeqCst) != 2 {
            return Err(format!(
                "the dependency change should trigger a refetch: expected 2 fetches, got {}",
                fetches.load(Ordering::SeqCst)
            ));
        }
        if user.value.get() != Some("user2".to_string()) {
            return Err("the refetch should update the resource value".to_string());
        }

        user_id.set(3);
        user_id.set(4);
        yield_to_platform(cx, Duration::from_millis(600)).await;
        cx.foreground_executor().spawn(async move {}).await;
        force_frame(cx, &any_handle)?;
        if user.value.get() != Some("user4".to_string()) {
            return Err("the resource should settle on the latest dependency value".to_string());
        }
        if user.loading.get() {
            return Err("loading should be false once settled".to_string());
        }

        yield_to_platform(cx, Duration::from_millis(600)).await;
        close_and_quit(cx, &handle)
    })
}

#[test]
fn resource_fetches_through_the_gpui_executor() {
    common::run_gui_test(resource_scenario);
}
