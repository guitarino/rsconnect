mod common;

#[test]
fn reactive_struct_workflow_reaches_vizia_effects() {
    common::run_headless(common::reactive_struct());
}
