//! # rsconnect_gpui
//!
//! Bridge between [`rsconnect`]'s signals-based reactive state and the
//! [GPUI](https://github.com/zed-industries/gpui) framework: rsconnect
//! signals, computeds, and effects exposed as GPUI-friendly bindings so
//! views can subscribe to reactive state and redraw on change.
//!
//! This is a skeleton crate: it has no functionality yet. The binding surface
//! will be added as features land.
//!
//! # Testing GUI code
//!
//! One scenario, two bootstraps, so the suite runs everywhere. The shared
//! harness lives in `tests/common/` (`run_gui_test` plus frame-pumping and
//! teardown helpers); scenarios are plain functions over `&mut AsyncApp` and
//! run unchanged in either mode. Current tests: `tests/hello_world.rs`
//! (open → render → verify → update → close) and `tests/counter.rs`
//! (simulate Increment-button clicks and validate the counter updates).
//!
//! - **Headless (default):** `cargo test` runs scenarios under gpui's
//!   `TestApp` harness: a real app/window/layout/draw pipeline, no screen, no
//!   native backend, no system dependencies.
//! - **Windowed (opt-in):** on a machine with a display and gpui's platform
//!   system dependencies installed (xcb/xkbcommon/fontconfig on Linux), run
//!   `cargo test --features windowed-tests` with `RSCONNECT_GPUI_WINDOWED=1`
//!   to run every scenario through gpui's native backend, in real windows.
//!   Both gates are required so plain `cargo test` never touches native code;
//!   a half-enabled setup falls back to headless with an explanation instead
//!   of failing.

#![deny(missing_docs)]

/// Placeholder so the crate has a documented public item; replaced by the
/// real binding surface once functionality is implemented.
pub const VERSION: &str = env!("CARGO_PKG_VERSION");
