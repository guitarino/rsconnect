mod common;

#[test]
fn computed_changes_reach_vizia_effects() {
    common::run_headless(common::computed());
}
