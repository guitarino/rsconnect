// Aggregates every scenario module into one libtest target, so gpui compiles
// once for the whole suite instead of once per test file.
mod common;

mod suite {
    mod t_00_counter_no_reactive;
    mod t_01_reactive_view;
    mod t_02_nested_views;
    mod t_03_reactive_derived;
    mod t_04_reactive_shared;
    mod t_05_reactive_lifecycle;
    mod t_06_gpui_resource;
    mod t_07_nested_effects;
    mod t_08_subscription_semantics;
    mod t_09_reactive_setup;
    mod t_10_component_context;
    mod t_11_reactive_child;
    mod t_12_two_ancestors_two_states;
    mod t_13_one_provider_two_states;
    mod t_14_reparenting;
    mod t_15_cycle_guard;
}
