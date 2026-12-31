//! The integration suite: one target, one subprocess per scenario.
//!
//! Floem is compiled once for the whole suite, and every scenario runs in a
//! fresh child process, so each starts from clean thread-local state and a
//! scenario that panics or hangs cannot take the others down. The parent
//! runner spawns children of this same executable with `RUN_SINGLE_TEST` set
//! to the scenario's name; pass a filter argument to run a subset:
//!
//! ```text
//! cargo test -p rsconnect_floem                        # every scenario, headless
//! cargo test -p rsconnect_floem -- t_00                # scenarios matching "t_00"
//! RSCONNECT_FLOEM_WINDOWED=1 cargo test -p rsconnect_floem --features windowed-tests
//! ```
//!
//! Scenario logic lives in `tests/suite/`; the tier mechanics in
//! `tests/common/`.

mod common;

mod suite {
    pub mod t_00_counter;
    pub mod t_01_read_forwarding;
    pub mod t_02_computed;
    pub mod t_03_disposal;
    pub mod t_04_remove_remote;
    pub mod t_05_transactions;
    pub mod t_06_untrack;
    pub mod t_07_reactive_setup;
}

type ScenarioFn = fn(common::Ctx) -> common::Scenario;

fn main() {
    let tests: &[(&str, ScenarioFn)] = &[
        (
            "t_00_counter::counter_scenario",
            suite::t_00_counter::counter_scenario,
        ),
        (
            "t_01_read_forwarding::read_forwarding_scenario",
            suite::t_01_read_forwarding::read_forwarding_scenario,
        ),
        (
            "t_02_computed::computed_scenario",
            suite::t_02_computed::computed_scenario,
        ),
        (
            "t_03_disposal::disposal_scenario",
            suite::t_03_disposal::disposal_scenario,
        ),
        (
            "t_04_remove_remote::remove_remote_scenario",
            suite::t_04_remove_remote::remove_remote_scenario,
        ),
        (
            "t_05_transactions::transactions_scenario",
            suite::t_05_transactions::transactions_scenario,
        ),
        (
            "t_06_untrack::untrack_scenario",
            suite::t_06_untrack::untrack_scenario,
        ),
        (
            "t_07_reactive_setup::reactive_setup_scenario",
            suite::t_07_reactive_setup::reactive_setup_scenario,
        ),
    ];

    // Child process: run the single requested test and exit cleanly
    if let Ok(single) = std::env::var("RUN_SINGLE_TEST") {
        let (_, scenario_fn) = tests
            .iter()
            .find(|(name, _)| *name == single)
            .unwrap_or_else(|| panic!("Unknown test: {single}"));
        common::run_scenario(scenario_fn);
        return;
    }

    // Parent runner: spawn a fresh subprocess per test (1 binary compiled, N
    // isolated processes)
    let filter = std::env::args().skip(1).find(|arg| !arg.starts_with('-'));
    let exe = std::env::current_exe().expect("failed to get current exe");

    for (name, _) in tests {
        if filter.as_deref().is_none_or(|f| name.contains(f)) {
            print!("test {name} ... ");
            let status = std::process::Command::new(&exe)
                .env("RUN_SINGLE_TEST", name)
                .status()
                .expect("failed to spawn test subprocess");

            assert!(status.success(), "test `{name}` failed!");
            println!("ok");
        }
    }
}
