#![allow(dead_code)]

use rsconnect::{memo, remove_remote, run_action, scope_with, signal};
use rsconnect_macros::reactive;
use rsconnect_vizia::VIZIA_REMOTE;
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use vizia_reactive::{Effect, Signal, SignalWrite};

pub fn expect_runs(runs: &Cell<usize>, expected: usize) -> Result<(), String> {
    if runs.get() != expected {
        return Err(format!(
            "expected {expected} effect runs, got {}",
            runs.get()
        ));
    }
    Ok(())
}

pub fn expect_last<T: PartialEq + std::fmt::Debug>(
    last: &RefCell<Option<T>>,
    expected: T,
) -> Result<(), String> {
    if last.borrow().as_ref() != Some(&expected) {
        return Err(format!(
            "expected last value {expected:?}, got {:?}",
            *last.borrow()
        ));
    }
    Ok(())
}

pub type Step = Box<dyn FnOnce() -> Result<(), String>>;

pub struct Scenario {
    #[cfg_attr(not(feature = "windowed-tests"), allow(dead_code))]
    display: Signal<String>,
    steps: Vec<Step>,
}

impl Scenario {
    pub fn new(display: Signal<String>) -> Self {
        Self {
            display,
            steps: Vec::new(),
        }
    }

    pub fn with_step(mut self, step: impl FnOnce() -> Result<(), String> + 'static) -> Self {
        self.steps.push(Box::new(step));
        self
    }
}

pub fn use_remote() {
    rsconnect::add_remote(VIZIA_REMOTE);
}

#[reactive(counter)]
pub struct Counter {
    pub count: i32,
}

pub fn counter_basic() -> Scenario {
    use_remote();
    let count = signal(0);

    let runs = Rc::new(Cell::new(0));
    let last = Rc::new(RefCell::new(None));
    let display = Signal::new(String::new());

    Effect::<(), _>::new({
        let (runs, last, display, count) = (runs.clone(), last.clone(), display, count);
        move |_| {
            let value = count.get();
            *last.borrow_mut() = Some(value);
            runs.set(runs.get() + 1);
            *display.write() = format!("Count: {value}");
        }
    });

    Scenario::new(display)
        .with_step({
            let (runs, last) = (runs.clone(), last.clone());
            move || {
                expect_runs(&runs, 1)?;
                expect_last(&last, 0)
            }
        })
        .with_step({
            let (runs, last, count) = (runs.clone(), last.clone(), count);
            move || {
                count.set(1);
                expect_runs(&runs, 2)?;
                expect_last(&last, 1)
            }
        })
        .with_step({
            let (runs, last, count) = (runs.clone(), last.clone(), count);
            move || {
                run_action(|| {
                    count.set(2);
                    count.set(3);
                });
                expect_runs(&runs, 3)?;
                expect_last(&last, 3)
            }
        })
}

pub fn counter_untracked() -> Scenario {
    use_remote();
    let count = signal(0);

    let runs = Rc::new(Cell::new(0));
    let display = Signal::new(String::new());

    Effect::<(), _>::new({
        let (runs, count) = (runs.clone(), count);
        move |_| {
            let _ = count.get_untracked();
            runs.set(runs.get() + 1);
        }
    });
    Effect::<(), _>::new({
        let (display, count) = (display, count);
        move |_| {
            *display.write() = format!("Count: {}", count.get());
        }
    });

    Scenario::new(display)
        .with_step({
            let runs = runs.clone();
            move || expect_runs(&runs, 1)
        })
        .with_step({
            let (runs, count) = (runs.clone(), count);
            move || {
                count.set(1);
                expect_runs(&runs, 1)?;
                if count.get() != 1 {
                    return Err(format!("rsconnect state unreadable: {}", count.get()));
                }
                Ok(())
            }
        })
}

pub fn reactive_struct() -> Scenario {
    use_remote();
    let counter = counter::Reactive::new(Counter { count: 0 });

    let runs = Rc::new(Cell::new(0));
    let last = Rc::new(RefCell::new(None));
    let display = Signal::new(String::new());

    Effect::<(), _>::new({
        let (runs, last, display, counter) = (runs.clone(), last.clone(), display, counter.clone());
        move |_| {
            let value = *counter.get_count();
            *last.borrow_mut() = Some(value);
            runs.set(runs.get() + 1);
            *display.write() = format!("Count: {value}");
        }
    });

    Scenario::new(display)
        .with_step({
            let (runs, last) = (runs.clone(), last.clone());
            move || {
                expect_runs(&runs, 1)?;
                expect_last(&last, 0)
            }
        })
        .with_step({
            let (runs, last, counter) = (runs.clone(), last.clone(), counter.clone());
            move || {
                let mut counter = counter;
                counter.change_count(|count| *count += 1);
                expect_runs(&runs, 2)?;
                expect_last(&last, 1)
            }
        })
        .with_step({
            let (runs, last, counter) = (runs.clone(), last.clone(), counter.clone());
            move || {
                run_action(|| {
                    let mut counter = counter.clone();
                    counter.change_count(|count| *count += 1);
                    counter.change_count(|count| *count += 1);
                });
                expect_runs(&runs, 3)?;
                expect_last(&last, 3)
            }
        })
}

pub fn computed() -> Scenario {
    use_remote();
    let source = signal(2);
    let doubled = memo(move || source.get() * 2);

    let runs = Rc::new(Cell::new(0));
    let last = Rc::new(RefCell::new(None));
    let display = Signal::new(String::new());

    Effect::<(), _>::new({
        let (runs, last, display, doubled) = (runs.clone(), last.clone(), display, doubled);
        move |_| {
            let value = doubled.get();
            *last.borrow_mut() = Some(value);
            runs.set(runs.get() + 1);
            *display.write() = format!("Doubled: {value}");
        }
    });

    Scenario::new(display)
        .with_step({
            let (runs, last) = (runs.clone(), last.clone());
            move || {
                expect_runs(&runs, 1)?;
                expect_last(&last, 4)
            }
        })
        .with_step({
            let (runs, last, source) = (runs.clone(), last.clone(), source);
            move || {
                source.set(5);
                expect_runs(&runs, 2)?;
                expect_last(&last, 10)
            }
        })
}

pub fn scope_dispose() -> Scenario {
    use_remote();
    let (scoped, scope) = scope_with(|| signal(0));

    let runs = Rc::new(Cell::new(0));
    let last = Rc::new(RefCell::new(None));
    let display = Signal::new(String::new());

    Effect::<(), _>::new({
        let (runs, last, display, scoped) = (runs.clone(), last.clone(), display, scoped);
        move |_| {
            let value = scoped.get();
            *last.borrow_mut() = Some(value);
            runs.set(runs.get() + 1);
            *display.write() = format!("Scoped: {value}");
        }
    });

    let live = signal(10);
    let runs_live = Rc::new(Cell::new(0));

    Scenario::new(display)
        .with_step({
            let (runs, last) = (runs.clone(), last.clone());
            move || {
                expect_runs(&runs, 1)?;
                expect_last(&last, 0)
            }
        })
        .with_step({
            let (runs, last, scoped) = (runs.clone(), last.clone(), scoped);
            move || {
                scoped.set(1);
                expect_runs(&runs, 2)?;
                expect_last(&last, 1)
            }
        })
        .with_step({
            let (last, display, scope, live, runs_live) =
                (last.clone(), display, scope, live, runs_live.clone());
            move || {
                scope.dispose();
                Effect::<(), _>::new({
                    let (runs_live, last, display, live) =
                        (runs_live.clone(), last.clone(), display, live);
                    move |_| {
                        let value = live.get();
                        *last.borrow_mut() = Some(value);
                        runs_live.set(runs_live.get() + 1);
                        *display.write() = format!("Live: {value}");
                    }
                });
                expect_runs(&runs_live, 1)?;
                expect_last(&last, 10)
            }
        })
        .with_step({
            let (last, live, runs_live) = (last.clone(), live, runs_live.clone());
            move || {
                live.set(11);
                expect_runs(&runs_live, 2)?;
                expect_last(&last, 11)
            }
        })
}

pub fn remove_remote_stops() -> Scenario {
    use_remote();
    let count = signal(0);

    let runs = Rc::new(Cell::new(0));
    let display = Signal::new(String::new());

    Effect::<(), _>::new({
        let (runs, display, count) = (runs.clone(), display, count);
        move |_| {
            runs.set(runs.get() + 1);
            *display.write() = format!("Count: {}", count.get());
        }
    });

    Scenario::new(display)
        .with_step({
            let runs = runs.clone();
            move || expect_runs(&runs, 1)
        })
        .with_step({
            let (runs, count) = (runs.clone(), count);
            move || {
                remove_remote(VIZIA_REMOTE);
                count.set(1);
                expect_runs(&runs, 1)?;
                if count.get() != 1 {
                    return Err(format!("rsconnect state unreadable: {}", count.get()));
                }
                Ok(())
            }
        })
}

pub fn run_headless(scenario: Scenario) {
    for step in scenario.steps {
        if let Err(err) = step() {
            panic!("GUI test failed (headless): {err}");
        }
    }
}

#[cfg(feature = "windowed-tests")]
pub fn run_windowed_main(scenario: Scenario) {
    use std::time::Duration;
    use vizia::prelude::{Application, Label, TimerAction, Window};

    let result: Rc<RefCell<Option<Result<(), String>>>> = Rc::new(RefCell::new(None));
    let result_for_app = Rc::clone(&result);
    let steps = Rc::new(RefCell::new(scenario.steps));
    let display = scenario.display;

    Application::new(move |cx| {
        let window_entity = Window::new(cx, move |cx| {
            Label::new(cx, display);
        })
        .entity();

        let steps_for_timer = Rc::clone(&steps);
        let result_for_timer = Rc::clone(&result_for_app);
        // Hold the window open a couple of extra ticks after the last step so the
        // final value actually renders instead of racing the close.
        let settle_ticks = Rc::new(Cell::new(2usize));
        let timer = cx.add_timer(Duration::from_millis(600), None, move |cx, action| {
            if !matches!(action, TimerAction::Tick(_)) {
                return;
            }
            if !steps_for_timer.borrow().is_empty() {
                let step = steps_for_timer.borrow_mut().remove(0);
                if let Err(err) = step() {
                    *result_for_timer.borrow_mut() = Some(Err(err));
                    cx.with_current(window_entity, |cx| cx.close_window());
                }
                return;
            }
            let remaining = settle_ticks.get();
            if remaining > 0 {
                settle_ticks.set(remaining - 1);
                return;
            }
            *result_for_timer.borrow_mut() = Some(Ok(()));
            cx.with_current(window_entity, |cx| cx.close_window());
        });
        cx.start_timer(timer);
    })
    .run()
    .expect("the vizia event loop failed");

    match result.borrow().clone() {
        Some(Ok(())) => {}
        Some(Err(err)) => panic!("GUI test failed (windowed): {err}"),
        None => panic!("GUI test failed (windowed): the scenario never completed"),
    }
}
