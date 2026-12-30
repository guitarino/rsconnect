//! Hook chaining: with a second recording remote registered alongside the
//! Freya remote, the rsconnect-side operations still complete, every hook
//! fires around the right region, and teardown runs on removal. Hook ordering
//! is registry mechanics with no on-screen counterpart, so this file stays
//! headless; it uses only rsconnect state (`#[reactive]` structs) plus marker
//! logs, with no Freya primitives beyond the remote itself.

use std::cell::RefCell;

use rsconnect::{Remote, scope};
use rsconnect_freya::FREYA_REMOTE;
use rsconnect_macros::reactive;

#[reactive(counter)]
struct Counter {
    count: i32,
}

thread_local! {
    static MARKERS: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
}

fn marker(s: &'static str) {
    MARKERS.with(|m| m.borrow_mut().push(s.to_string()));
}

fn markers() -> Vec<String> {
    MARKERS.with(|m| m.borrow().clone())
}

/// A recording remote: Remote fields are fn pointers, so the recorder logs
/// through a thread-local rather than a captured cell.
fn recorder() -> Remote {
    Remote {
        create_signal: |_| marker("create"),
        read_signal: |_| marker("read"),
        remove_signal: |_| marker("remove"),
        untrack: |f| {
            marker("untrack-enter");
            f();
            marker("untrack-exit");
        },
        run_action: |f| {
            marker("action-enter");
            f();
            marker("action-exit");
        },
        on_remote_cleanup: || marker("teardown"),
    }
}

#[test]
fn hooks_chain_around_every_operation() {
    rsconnect::add_remote(FREYA_REMOTE);
    rsconnect::add_remote(recorder());

    // Creation and tracked reads forward to both remotes.
    let counter = counter::Reactive::new(Counter { count: 1 });
    assert!(markers().contains(&"create".to_string()));

    let _ = counter.get_count();
    assert!(markers().contains(&"read".to_string()));

    // untrack brackets the body and returns its result.
    let result = untrack_marker(99);
    assert_eq!(result, 99);
    let log = markers();
    let body = log.iter().position(|x| x == "body").unwrap();
    assert!(log[..body].contains(&"untrack-enter".to_string()));
    assert!(log[body..].contains(&"untrack-exit".to_string()));

    // run_action brackets the body and returns its result.
    let result = action_marker(7);
    assert_eq!(result, 7);
    let log = markers();
    let body = log.iter().rposition(|x| x == "body").unwrap();
    assert!(log[..body].contains(&"action-enter".to_string()));
    assert!(log[body..].contains(&"action-exit".to_string()));

    // Disposal is forwarded to both remotes.
    let scope_handle = scope(|| {
        let scoped = counter::Reactive::new(Counter { count: 0 });
        let _ = scoped.get_count();
    });
    scope_handle.dispose();
    assert!(markers().contains(&"remove".to_string()));

    // Removing the recorder runs its teardown; the Freya remote keeps working.
    rsconnect::remove_remote(recorder());
    assert!(markers().contains(&"teardown".to_string()));

    let mut s2 = counter::Reactive::new(Counter { count: 2 });
    let _ = s2.get_count();
    s2.change_count(|v| *v = 3);
    assert_eq!(*s2.get_count(), 3);
}

fn untrack_marker(result: i32) -> i32 {
    rsconnect::untrack(|| {
        marker("body");
        result
    })
}

fn action_marker(result: i32) -> i32 {
    rsconnect::run_action(|| {
        marker("body");
        result
    })
}
