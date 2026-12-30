use crate::common;

use common::{ScenarioFuture, close_and_quit, force_frame, yield_to_platform};
use gpui::{AnyWindowHandle, AsyncApp, Context, Window, WindowOptions, div, prelude::*, rgb};
use rsconnect::run_action;
use rsconnect_gpui::{ReactiveRender, ReactiveView};
use rsconnect_macros::{reactive, reactive_derived};
use std::cell::Cell;
use std::rc::Rc;
use std::time::Duration;

#[reactive(profile, profile_derived)]
struct Profile {
    first_name: String,
    last_name: String,
}

#[reactive_derived(profile_derived, profile)]
trait ProfileDerived {
    fn full_name(&self) -> String {
        format!("{} {}", *self.get_first_name(), *self.get_last_name())
    }
}

struct ProfileView {
    profile: profile::Reactive,

    render_count: Rc<Cell<usize>>,
}

impl ReactiveRender for ProfileView {
    fn render(
        &mut self,
        _window: &mut Window,
        cx: &mut Context<ReactiveView<Self>>,
    ) -> impl IntoElement {
        self.render_count.set(self.render_count.get() + 1);

        div()
            .size_full()
            .bg(rgb(0x1e1e1e))
            .text_color(rgb(0xe0e0e0))
            .child(
                div()
                    .id("rename")
                    .px_3()
                    .py_1()
                    .rounded_md()
                    .bg(rgb(0x3c3c3c))
                    .child("Rename")
                    .on_click(cx.listener(|this, _, _, _| {
                        this.profile
                            .change_first_name(|name| *name = "Ada".to_string());
                    })),
            )
            .child(format!("Name: {}", *self.profile.get_full_name()))
    }
}

fn read_full_name(
    cx: &mut AsyncApp,
    handle: &gpui::WindowHandle<ReactiveView<ProfileView>>,
) -> Result<String, String> {
    cx.update(|cx| {
        handle
            .read(cx)
            .map(|view| view.profile.get_full_name().to_string())
            .ok()
    })
    .ok_or_else(|| "no root view to read from".to_string())
}

fn profile_scenario(cx: &mut AsyncApp) -> ScenarioFuture<'_> {
    Box::pin(async move {
        let render_count = Rc::new(Cell::new(0usize));
        let view_render_count = Rc::clone(&render_count);

        let opening = cx.open_window(WindowOptions::default(), move |_window, ctx| {
            ctx.new(|_| {
                ReactiveView::new(ProfileView {
                    profile: profile::Reactive::new(Profile {
                        first_name: "Ada".to_string(),
                        last_name: "Lovelace".to_string(),
                    }),
                    render_count: view_render_count,
                })
            })
        });
        let handle = opening
            .await
            .map_err(|err| format!("opening the window failed: {err}"))?;
        let any_handle = AnyWindowHandle::from(handle);

        yield_to_platform(cx, Duration::from_millis(600)).await;

        force_frame(cx, &any_handle)?;
        if render_count.get() < 1 {
            return Err("profile view was never rendered".to_string());
        }
        if read_full_name(cx, &handle)? != "Ada Lovelace" {
            return Err("unexpected initial derived value".to_string());
        }

        let mut profile = cx
            .update(|cx| handle.read(cx).map(|view| view.profile.clone()).ok())
            .ok_or_else(|| "no root view to read from".to_string())?;
        profile.change_first_name(|name| *name = "Grace".to_string());

        force_frame(cx, &any_handle)?;
        if render_count.get() < 2 {
            return Err("the derived change did not render into a new frame".to_string());
        }
        if read_full_name(cx, &handle)? != "Grace Lovelace" {
            return Err(format!(
                "unexpected derived value after the change: {}",
                read_full_name(cx, &handle)?
            ));
        }
        yield_to_platform(cx, Duration::from_millis(600)).await;

        run_action(|| {
            profile.change_first_name(|name| *name = "Katherine".to_string());
            profile.change_last_name(|name| *name = "Hopper".to_string());
        });

        force_frame(cx, &any_handle)?;
        if read_full_name(cx, &handle)? != "Katherine Hopper" {
            return Err(format!(
                "unexpected derived value after the batched change: {}",
                read_full_name(cx, &handle)?
            ));
        }

        yield_to_platform(cx, Duration::from_millis(600)).await;

        close_and_quit(cx, &handle)
    })
}

#[test]
fn reactive_derived_state_renders_and_updates() {
    common::run_gui_test(profile_scenario);
}
