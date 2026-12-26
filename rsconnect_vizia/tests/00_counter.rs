mod common;

#[test]
fn counter_changes_reach_vizia_effects() {
    common::run_headless(common::counter_basic());
}

#[test]
fn untracked_reads_do_not_subscribe() {
    common::run_headless(common::counter_untracked());
}
