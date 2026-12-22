//! Safety and exclusivity probes for the nested-reactive borrow machinery and
//! the signal-layer unchecked-write guard.
//!
//! Consolidates the former `5_nested_unsafety`, `6_guard_probe`,
//! `7_guard_interactions`, and `8_reader_exclusivity_example` files. Several
//! tests deliberately stress the unsafe surface; they document real behavior
//! (panics / retargeting) rather than asserting ideal behavior.

use rsconnect::{scope_with, signal};
use rsconnect_macros::{reactive, reactive_derived};

// ---- nested-reactive fixtures ----

#[reactive(business, business_derived)]
struct Business {
    sales: business_sales::Reactive,
}

#[reactive(business_sales)]
struct BusinessSales {
    item_price_dollar: f32,
    items_sold: u32,
}

#[reactive_derived(business_derived, business)]
trait BusinessDerived {
    /// Reads the nested field through `get_sales()`; recomputes lazily, so it
    /// observes the signal *after* any unchecked guard from a nested change has
    /// dropped (exclusivity does not break derived memos).
    fn doubled_price(&self) -> f32 {
        *self.get_sales().get_item_price_dollar() * 2.0
    }
}

fn make_business() -> business::Reactive {
    business::Reactive::new(Business {
        sales: business_sales::Reactive::new(BusinessSales {
            item_price_dollar: 20.0,
            items_sold: 6,
        }),
    })
}

fn replacement_sales() -> business_sales::Reactive {
    business_sales::Reactive::new(BusinessSales {
        item_price_dollar: 99.0,
        items_sold: 1,
    })
}

/// Extract a readable message from a caught unwind payload.
fn panic_msg(err: &Box<dyn std::any::Any + Send>) -> String {
    err.downcast_ref::<&str>()
        .copied()
        .or_else(|| err.downcast_ref::<String>().map(|s| s.as_str()))
        .unwrap_or("")
        .to_string()
}

// ---- nested-reactive probes ----

/// Baseline + derived memo: the sanctioned nested-change path notifies without
/// batching, leaves untouched fields alone, and a lazily-recomputed derived memo
/// observes the new value. (Merges the old `t0` baseline and the reader-
/// exclusivity memo example.)
#[test]
fn nested_change_notifies_and_memo_recomputes() {
    let b = make_business();
    b.get_mut_sales()
        .into_borrow()
        .change_item_price_dollar(|v| *v = 30.0);

    assert_eq!(*b.get_sales().get_item_price_dollar(), 30.0);
    assert_eq!(*b.get_sales().get_items_sold(), 6); // untouched field
    assert_eq!(*b.get_doubled_price(), 60.0); // memo recomputed: 2 * 30
}

/// Chaining: each borrow change method returns `&mut Self`, so two different
/// nested fields mutate in a single expression.
#[test]
fn nested_mutations_chain() {
    let b = make_business();
    b.get_mut_sales()
        .into_borrow()
        .change_item_price_dollar(|v| *v = 30.0)
        .change_items_sold(|v| *v = 7);

    assert_eq!(*b.get_sales().get_item_price_dollar(), 30.0);
    assert_eq!(*b.get_sales().get_items_sold(), 7);
}

/// Regular change methods chain too: each wrapper returns `&mut Self`.
#[test]
fn regular_change_methods_chain() {
    let mut s = business_sales::Reactive::new(BusinessSales {
        item_price_dollar: 20.0,
        items_sold: 6,
    });
    s.change_item_price_dollar(|v| *v = 30.0)
        .change_items_sold(|v| *v = 7);

    assert_eq!(*s.get_item_price_dollar(), 30.0);
    assert_eq!(*s.get_items_sold(), 7);
}

/// A held borrow is not tied to the original object's identity: replacing the
/// field silently retargets the (stale) borrow to the replacement.
#[test]
fn stale_borrow_retargets_after_field_replacement() {
    let mut b = make_business();
    let mut borrow = b.get_mut_sales().into_borrow();
    b.change_sales(|s| *s = replacement_sales());

    let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        borrow.change_item_price_dollar(|v| *v = 30.0);
    }));
    assert!(!outcome.is_err(), "stale-borrow use must be memory-safe");
    assert_eq!(*b.get_sales().get_item_price_dollar(), 30.0); // hit NEW object (99 -> 30)
    assert_eq!(*b.get_sales().get_items_sold(), 1); // old had 6
}

/// Using a borrow after its owner is dropped is a safe panic, not UB: samara
/// resolves the dead node and refuses before any raw pointer is touched.
#[test]
fn use_after_dispose_panics_safely() {
    let mut borrow = {
        let b = make_business();
        b.get_mut_sales().into_borrow()
    }; // owner dropped -> scope (and signal_sales) disposed

    let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        borrow.change_item_price_dollar(|v| *v = 30.0);
    }));
    let err = outcome.expect_err("use-after-dispose must panic, not corrupt");
    assert!(
        panic_msg(&err).contains("after cleanup"),
        "expected samara cleanup panic"
    );
}

/// Replacing the field from inside its own change closure is blocked: the
/// unchecked guard pins a read borrow on the outer field signal, so the
/// `WRITING` borrow `change_sales` needs conflicts (no latent UB).
#[test]
fn mid_change_replacement_is_blocked() {
    let b = make_business();
    let mut borrow = b.get_mut_sales().into_borrow();
    let b2 = std::cell::RefCell::new(b.clone());

    let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        borrow.change_item_price_dollar(|_v| {
            b2.borrow_mut().change_sales(|s| *s = replacement_sales());
        });
    }));
    let err = outcome.expect_err("mid-change replacement must be blocked");
    assert!(
        panic_msg(&err).contains("already borrowed as readable"),
        "expected read/write borrow conflict"
    );
}

/// Two separately-held borrows mutate sequentially; their unchecked guards never
/// coexist, so the exclusivity registry does not fire (last-write-wins). Handle
/// lifetime is not enforced — only concurrent access is.
#[test]
fn sequential_borrows_are_not_exclusive() {
    let b = make_business();
    let mut borrow1 = b.get_mut_sales().into_borrow();
    let mut borrow2 = b.get_mut_sales().into_borrow();

    let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        borrow1.change_item_price_dollar(|v| *v = 11.0);
        borrow2.change_item_price_dollar(|v| *v = 22.0);
    }));
    assert!(!outcome.is_err(), "sequential borrows do not overlap");
    assert_eq!(*b.get_sales().get_item_price_dollar(), 22.0);
}

// ---- signal guard / registry probes ----

/// An outstanding unchecked guard keeps its target slot alive (it holds a read
/// borrow), so disposing the owning scope and reusing the slot cannot corrupt
/// the guard's value.
#[test]
fn unchecked_guard_survives_dispose_and_reuse() {
    let (s, scope) = scope_with(|| signal(42u32));
    // SAFETY: single-threaded probe; nothing else touches `s` while the guard lives.
    let mut guard = unsafe { s.get_mut_unchecked() };

    scope.dispose();
    let _reuse = scope_with(|| (signal(1u64), signal(2.0f64), signal(3usize), signal(4u8)));

    *guard += 1;
    assert_eq!(*guard, 43); // not corrupted by slot reuse
}

/// Overlapping unchecked mutable access on the same signal is rejected by the
/// rsconnect registry (no samara `WRITING` borrow, so no dependent read-panic
/// and no notification).
#[test]
fn overlapping_unchecked_writes_are_rejected() {
    let s = signal(1u32);
    let g1 = unsafe { s.get_mut_unchecked() };

    // SAFETY: `s` stays alive; the second acquisition panics inside `new`.
    let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let _g2 = unsafe { s.get_mut_unchecked() };
    }));
    let err = outcome.expect_err("overlapping unchecked writes must be rejected");
    assert!(panic_msg(&err).contains("already outstanding"));

    drop(g1);
    let mut g3 = unsafe { s.get_mut_unchecked() };
    *g3 += 41;
    assert_eq!(*g3, 42);
}

/// While an unchecked guard is outstanding, checked `read`, `peek`, and `write`
/// are rejected by the registry; after it drops, checked access works again.
#[test]
fn unchecked_guard_blocks_checked_reads_and_writes() {
    let s = signal(7u32);
    let ug = unsafe { s.get_mut_unchecked() };

    for label in ["read", "peek", "write"] {
        let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| match label {
            "read" => {
                let _r = s.read();
            }
            "peek" => {
                let _r = s.peek();
            }
            _ => {
                let _w = s.write();
            }
        }));
        let err = outcome.expect_err(&format!(
            "{label} must be rejected while an unchecked guard is outstanding"
        ));
        if label == "write" {
            assert!(panic_msg(&err).contains("write guard"));
        }
    }

    drop(ug);
    assert_eq!(*s.read(), 7);
}

/// Regular mutation calls (`set`, `set_silent`, `update`) conflict with the
/// unchecked guard's held read borrow via samara's native write-checks.
#[test]
fn unchecked_guard_blocks_regular_mutations() {
    let s = signal(1u32);
    let _ug = unsafe { s.get_mut_unchecked() };

    for label in ["set", "set_silent", "update"] {
        let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| match label {
            "set" => s.set(5),
            "set_silent" => s.set_silent(6),
            _ => s.update(|v| *v = 7),
        }));
        assert!(
            outcome.is_err(),
            "{label} must conflict with the outstanding unchecked guard"
        );
    }
}

// ---- unchecked-write exclusivity vs. checked guards ----

/// An unchecked write is exclusive: creating it is rejected while a shared
/// read guard is outstanding for the same node. samara allows stacked read
/// borrows, so this was previously NOT caught — the guard would have aliased
/// the value through its raw pointer. The registry counts live read guards
/// explicitly; the rejected attempt leaves no stale registry state.
#[test]
fn unchecked_write_rejected_while_read_guard_held() {
    let s = signal(5u32);
    let read = s.read();

    let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let _ug = unsafe { s.get_mut_unchecked() };
    }));
    let err = outcome.expect_err("unchecked write must be rejected while a read guard is held");
    assert!(panic_msg(&err).contains("read guard"));

    // Dropping the read guard fully releases the registry: the unchecked write
    // then succeeds (the caught panic above registered nothing).
    drop(read);
    let mut ug = unsafe { s.get_mut_unchecked() };
    *ug += 5;
    assert_eq!(*ug, 10);
}

/// An unchecked write is rejected while a checked `SignalWriteGuard` is
/// outstanding. samara would also reject this as a side effect of its
/// `WRITING`/`READ_MASK` conflict, but rsconnect now checks explicitly and
/// names the offending guard kind.
#[test]
fn unchecked_write_rejected_while_write_guard_held() {
    let s = signal(5u32);
    let write = s.write();

    let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let _ug = unsafe { s.get_mut_unchecked() };
    }));
    let err = outcome.expect_err("unchecked write must be rejected while a write guard is held");
    assert!(panic_msg(&err).contains("write guard"));

    drop(write);
    let mut ug = unsafe { s.get_mut_unchecked() };
    *ug += 5;
    assert_eq!(*ug, 10);
}

/// While an unchecked guard is outstanding, the public node-key constructors
/// are rejected too: every guard path validates against the same borrow
/// registry. (`SignalReadGuard::new*` previously succeeded here — samara allows
/// stacked read borrows — aliasing the value through the guard's raw pointer.)
#[test]
fn unchecked_guard_blocks_public_guard_constructors() {
    let s = signal(1u32);
    let key = s.key();
    let _ug = unsafe { s.get_mut_unchecked() };

    for label in [
        "SignalReadGuard::new",
        "SignalReadGuard::new_untracked",
        "SignalWriteGuard::new",
    ] {
        let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| match label {
            "SignalReadGuard::new" => {
                let _r: rsconnect::SignalReadGuard<'_, u32> = rsconnect::SignalReadGuard::new(key);
            }
            "SignalReadGuard::new_untracked" => {
                let _r: rsconnect::SignalReadGuard<'_, u32> =
                    rsconnect::SignalReadGuard::new_untracked(key);
            }
            _ => {
                let _w: rsconnect::SignalWriteGuard<'_, u32> =
                    rsconnect::SignalWriteGuard::new(key);
            }
        }));
        let err = outcome.expect_err(&format!(
            "{label} must be rejected while an unchecked guard is outstanding"
        ));
        assert!(panic_msg(&err).contains("write guard"));
    }
}

/// Shared read borrows stack legitimately, so the exclusivity check counts
/// them: one remaining read guard is enough to reject an unchecked write, and
/// dropping all of them re-enables it.
#[test]
fn stacked_read_guards_block_and_release_cleanly() {
    let s = signal(1u32);
    let tracked = s.read();
    let peeked = s.peek();

    // Both guards outstanding: rejected.
    let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let _ug = unsafe { s.get_mut_unchecked() };
    }));
    let err = outcome.expect_err("must be rejected while read guards are held");
    assert!(panic_msg(&err).contains("read guard"));

    // One dropped: the other still counts, so still rejected.
    drop(tracked);
    let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let _ug = unsafe { s.get_mut_unchecked() };
    }));
    let err = outcome.expect_err("must be rejected while a read guard is held");
    assert!(panic_msg(&err).contains("read guard"));

    // All dropped: the unchecked write succeeds (registry fully released).
    drop(peeked);
    let mut ug = unsafe { s.get_mut_unchecked() };
    *ug += 1;
    assert_eq!(*ug, 2);
}
