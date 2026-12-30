//! Reactive setup: the provider hook's contract, exercised headless through
//! FREYA_REMOTE, plus a windowed-tier UI that owns its state with
//! `use_reactive_provider` and reads it from a child component with
//! `use_reactive_state`.
//!
//! The windowed tier drives the UI itself: the root owns the state, the label
//! reads it, and the scenario performs the Rename button's write on that same
//! instance, then verifies the label re-rendered with the new name. No click
//! required. The headless tier verifies what the hooks are built on: state
//! provided from a setup mirrors through the remote, and disposing the
//! provider's scope (what `use_drop` does when the component unmounts) stops
//! its delivery while a sibling instance keeps mirroring.
//!
//! This scenario runs inside the `00_run_suite` target, which spawns one
//! subprocess per scenario; see `tests/common` for the tier mechanics.

use crate::common;

use std::{cell::RefCell, rc::Rc};

use freya::prelude::{Button, ChildrenExt, Component, Effect, IntoElement, label, rect};
use rsconnect::ReactiveSetup;
use rsconnect_freya::{use_reactive_provider, use_reactive_state};
use rsconnect_macros::reactive;

#[reactive(profile)]
struct Profile {
    name: String,
}

/// The write the Rename button performs. The windowed scenario body drives
/// this same function, so the test re-renders the label without a click.
fn rename_to_lovelace(profile: &profile::Reactive) {
    let mut profile = profile.clone();
    profile.change_name(|name| *name = format!("{name} Lovelace"));
}

/// Consumer component: reads the provided state through `use_reactive_state`
/// and records every name it renders, so `verify` can confirm the label
/// re-rendered when the scenario drove the write. The tracked read subscribes
/// it, so a write to the provided state re-renders it.
#[derive(PartialEq)]
struct ProfileLabel {
    rendered: Rc<RefCell<Vec<String>>>,
}

impl Component for ProfileLabel {
    fn render(&self) -> impl IntoElement {
        let name = use_reactive_state(|profile: &profile::Reactive| profile.get_name().to_string());
        self.rendered.borrow_mut().push(name.clone());
        label().text(format!("Name: {name}"))
    }
}

pub(crate) fn reactive_setup_scenario(ctx: common::Ctx) -> common::Scenario {
    let setup = ReactiveSetup::new(|| {
        profile::Reactive::new(Profile {
            name: "Ada".to_string(),
        })
    });

    // Shared with the scenario body: the provider's state instance, so the
    // body can drive the Rename write itself, and the names the label
    // rendered, so `verify` can confirm the re-render.
    let ui_state: Rc<RefCell<Option<profile::Reactive>>> = Rc::new(RefCell::new(None));
    let rendered_names: Rc<RefCell<Vec<String>>> = Rc::new(RefCell::new(Vec::new()));

    // Windowed tier UI: the root owns the state with the provider hook, the
    // child component reads it, and the button writes through the handle.
    let ui = Box::new({
        let setup = setup.clone();
        let ui_state = Rc::clone(&ui_state);
        let rendered_names = Rc::clone(&rendered_names);
        move || {
            let profile = use_reactive_provider(&setup);
            *ui_state.borrow_mut() = Some(profile.clone());
            rect()
                .child(ProfileLabel {
                    rendered: Rc::clone(&rendered_names),
                })
                .child(
                    Button::new()
                        .on_press({
                            let profile = profile.clone();
                            move |_| rename_to_lovelace(&profile)
                        })
                        .child("Rename"),
                )
                .into_element()
        }
    });

    // Headless contract: two instances provided from one setup behave like two
    // provider components in one tree. Disposing one instance's scope stops
    // its delivery and leaves the other mirroring. The windowed tier skips
    // this: the rename below already proves a write reaches a subscribed
    // component under the real event loop.
    let profile_observed = Rc::new(RefCell::new(Vec::new()));
    let sibling_observed = Rc::new(RefCell::new(Vec::new()));

    let windowed = ctx.windowed();
    let verify = Box::new({
        let rendered_names = Rc::clone(&rendered_names);
        let profile_observed = Rc::clone(&profile_observed);
        let sibling_observed = Rc::clone(&sibling_observed);
        move || {
            if windowed {
                // Collapse repeated renders of the same name: extra frames
                // must not mask the one re-render the write caused.
                let mut rendered = rendered_names.borrow().clone();
                rendered.dedup();
                assert_eq!(
                    rendered,
                    vec!["Ada".to_string(), "Ada Lovelace".to_string()],
                    "the label re-rendered when the scenario drove the Rename write"
                );
            } else {
                assert_eq!(
                    *profile_observed.borrow(),
                    vec!["Ada".to_string(), "Grace".to_string()],
                    "the provided state delivered its initial value and one change"
                );
                assert_eq!(
                    *sibling_observed.borrow(),
                    vec!["Ada".to_string(), "Hopper".to_string()],
                    "the sibling instance kept mirroring after the first scope was disposed"
                );
            }
        }
    });

    let body = Box::pin(async move {
        if windowed {
            // Let the window render its first frame: the provider hook owns
            // the state and the label subscribes to it.
            ctx.pace().await;
            let ui_profile = ui_state
                .borrow()
                .clone()
                .expect("the window never rendered the provider's state");
            // Drive the same write the Rename button performs, so the label
            // re-renders without anyone clicking.
            rename_to_lovelace(&ui_profile);
            // Hold the new name on screen long enough to watch it land.
            ctx.pace().await;
            return;
        }

        let (mut profile, profile_scope) = setup.mount();
        let (mut sibling, _sibling_scope) = setup.mount();

        Effect::create_global({
            let profile = profile.clone();
            let profile_observed = Rc::clone(&profile_observed);
            move || {
                profile_observed
                    .borrow_mut()
                    .push(profile.get_name().to_string());
            }
        });
        Effect::create_global({
            let sibling = sibling.clone();
            let sibling_observed = Rc::clone(&sibling_observed);
            move || {
                sibling_observed
                    .borrow_mut()
                    .push(sibling.get_name().to_string());
            }
        });

        // Let the observers subscribe before the first change.
        ctx.pace().await;

        profile.change_name(|name| *name = "Grace".to_string());
        ctx.pace().await;

        // Unmount the first provider: its scope goes, and delivery stops with it.
        profile_scope.dispose();

        sibling.change_name(|name| *name = "Hopper".to_string());
        ctx.pace().await;
    });

    common::Scenario {
        title: "rsconnect_freya · reactive setup",
        ui: Some(ui),
        body,
        verify,
    }
}
