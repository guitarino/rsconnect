mod common;

#[test]
fn disposing_a_scope_leaves_later_state_working() {
    common::run_headless(common::scope_dispose());
}

#[test]
fn removing_the_remote_stops_propagation() {
    common::run_headless(common::remove_remote_stops());
}
