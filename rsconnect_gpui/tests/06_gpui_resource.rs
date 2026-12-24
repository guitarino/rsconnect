use gpui::TestApp;
use rsconnect::{Resource, signal};
use rsconnect_gpui::gpui_resource;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

#[test]
fn resource_fetches_through_the_gpui_executor() {
    let app = TestApp::new();
    let executor = app.foreground_executor().clone();

    let fetches = Arc::new(AtomicUsize::new(0));
    let user_id = signal(1);

    let user: Resource<String> = gpui_resource(&executor, {
        let fetches = Arc::clone(&fetches);
        move || {
            let id = user_id.get();
            fetches.fetch_add(1, Ordering::SeqCst);
            async move { format!("user{id}") }
        }
    });

    app.run_until_parked();
    assert_eq!(
        user.value.get(),
        Some("user1".to_string()),
        "the first fetch should complete through the gpui executor"
    );
    assert_eq!(fetches.load(Ordering::SeqCst), 1);
    assert!(
        !user.loading.get(),
        "loading should be false once the fetch completed"
    );

    user_id.set(2);
    app.run_until_parked();
    assert_eq!(
        user.value.get(),
        Some("user2".to_string()),
        "the refetch should update the resource value"
    );
    assert_eq!(fetches.load(Ordering::SeqCst), 2);

    user_id.set(3);
    user_id.set(4);
    app.run_until_parked();
    assert_eq!(
        user.value.get(),
        Some("user4".to_string()),
        "the resource should settle on the latest dependency value"
    );
    assert!(!user.loading.get(), "loading should be false once settled");
}
