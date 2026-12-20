//! Lazily evaluated derived values: [`Computed`] and [`ComputedRef`].
//!
//! Wraps `samara_signals::{Computed, computed, memo}`.
//!
//! Note: samara does not export its `ComputedRef` guard type; it is only
//! reachable through `Computed::read`/`peek`. To keep our guards nameable
//! (so they can appear in type positions and struct fields), [`ComputedRef`]
//! stores samara's guard inline via `inline_dyn::InlineDyn`, erasing it
//! behind `dyn Deref`. samara's guard is a thin `NodeKey` wrapper that fits
//! the default pointer-sized inline storage, so guards are allocation-free;
//! should a future samara grow the guard, the size check fails at compile
//! time. No `unsafe` is involved in this crate.

use crate::types::Location;
use inline_dyn::InlineDyn;
use std::ops::Deref;

/// Derived value recomputed from its dependencies.
///
/// Wraps [`samara_signals::Computed`](https://github.com/wuzekang/samara).
///
/// Use [`Computed::memo`] (or the [`memo`] function) for values that only
/// propagate when the result actually changes (`PartialEq`), and [`computed`]
/// when the getter needs the previous value.
pub struct Computed<T> {
    inner: samara_signals::Computed<T>,
}

impl<T> Computed<T> {
    pub(crate) fn from_inner(inner: samara_signals::Computed<T>) -> Self {
        Self { inner }
    }
}

impl<T> Clone for Computed<T> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<T> Copy for Computed<T> {}

impl<T: 'static> Computed<T> {
    /// Create a computed whose getter receives the previous value as
    /// `Option<T>` (`None` before the first evaluation). The [`computed`]
    /// function is the usual entry point and captures the caller
    /// automatically.
    ///
    /// Wraps [`samara_signals::Computed::new`](https://github.com/wuzekang/samara).
    pub fn new<F>(getter: F, caller: Location) -> Self
    where
        F: Fn(Option<T>) -> T + 'static,
    {
        Self::from_inner(samara_signals::Computed::new(getter, caller))
    }

    /// Register this computed as a dependency of the active effect.
    ///
    /// Wraps [`samara_signals::Computed::track`](https://github.com/wuzekang/samara).
    pub fn track(&self) {
        self.inner.track();
    }

    /// Track and borrow the current value; the returned [`ComputedRef`]
    /// dereferences to it.
    ///
    /// Wraps [`samara_signals::Computed::read`](https://github.com/wuzekang/samara).
    pub fn read(&self) -> ComputedRef<'_, T> {
        self.inner.track();
        ComputedRef {
            guard: inline_dyn::inline_dyn!(self.inner.peek()),
        }
    }

    /// Read the current value without subscribing to it; refreshes lazily
    /// if dirty.
    ///
    /// Wraps [`samara_signals::Computed::peek`](https://github.com/wuzekang/samara).
    pub fn peek(&self) -> ComputedRef<'_, T> {
        ComputedRef {
            guard: inline_dyn::inline_dyn!(self.inner.peek()),
        }
    }
}

impl<T: 'static + Clone> Computed<T> {
    /// Read the current value (tracked), cloning it.
    ///
    /// Wraps [`samara_signals::Computed::get`](https://github.com/wuzekang/samara).
    pub fn get(&self) -> T {
        self.inner.get()
    }
}

impl<T: PartialEq + 'static> Computed<T> {
    /// Create a memo with an explicit creation location; it propagates only
    /// when the result differs from the previous one. The [`memo`] function
    /// is the usual entry point and captures the caller automatically.
    ///
    /// Wraps [`samara_signals::Computed::memo`](https://github.com/wuzekang/samara).
    pub fn memo<F>(getter: F, caller: Location) -> Self
    where
        F: Fn() -> T + 'static,
    {
        Self::from_inner(samara_signals::Computed::memo(getter, caller))
    }
}

/// Create a memo: a lazily evaluated derived value that recomputes only when
/// read while dirty and propagates only when the result differs from the
/// previous one. Dependency tracking is dynamic: every evaluation re-collects
/// its dependencies, so a branch that stops reading a value stops depending
/// on it.
///
/// Wraps [`samara_signals::memo`](https://github.com/wuzekang/samara).
///
/// # Examples
///
/// ```
/// use rsconnect::{effect, memo, signal};
///
/// let mother = signal(55_000);
/// let father = signal(34_000);
/// let son = signal(15_000);
/// let taxable = signal(true);
///
/// let total_tax = memo(move || {
///     println!("Calculating total tax");
///     if taxable.get() {
///         mother.get() / 5 + father.get() / 10 + son.get() / 20
///     } else {
///         0
///     }
/// });
///
/// effect(move || println!("Total family tax: {}", total_tax.get()));
/// // LOGS: Calculating total tax
/// // LOGS: Total family tax: 15150
///
/// mother.set(65_000);
/// // LOGS: Calculating total tax
/// // LOGS: Total family tax: 17150
///
/// taxable.set(false);
/// // LOGS: Calculating total tax
/// // LOGS: Total family tax: 0
///
/// mother.set(75_000);
/// // (nothing is logged: the memo no longer depends on any income)
/// ```
#[track_caller]
pub fn memo<T, F>(getter: F) -> Computed<T>
where
    T: PartialEq + 'static,
    F: Fn() -> T + 'static,
{
    crate::dispose::note_thread_usage();
    Computed::from_inner(samara_signals::memo(getter))
}

/// Like [`memo`], but the getter receives the previous value as `Option<T>`
/// and there is no equality check. Use it when the getter needs the previous
/// result.
///
/// Wraps [`samara_signals::computed`](https://github.com/wuzekang/samara).
#[track_caller]
pub fn computed<T, F>(getter: F) -> Computed<T>
where
    T: 'static,
    F: Fn(Option<T>) -> T + 'static,
{
    crate::dispose::note_thread_usage();
    Computed::from_inner(samara_signals::computed(getter))
}

/// Borrowed view of a computed's current value, returned by [`Computed::read`]
/// and [`Computed::peek`]. Dereferences to the value.
///
/// Nameable like any other guard type: it can be bound, passed around, and
/// stored in struct fields. Dropping it releases nothing (the borrow bookkeeping
/// lives in samara's node); it is a pure read view.
///
/// [samara](https://github.com/wuzekang/samara) does not export its guard
/// type, so it is stored type-erased behind `dyn Deref` in inline storage: no
/// heap allocation, at the cost of a fixed pointer-sized field. The concrete
/// guard is samara's thin `NodeKey` wrapper, which fits the default storage;
/// a too-small guard is a compile error, not undefined behavior.
pub struct ComputedRef<'a, T> {
    guard: InlineDyn<dyn Deref<Target = T> + 'a>,
}

impl<T: 'static> Deref for ComputedRef<'_, T> {
    type Target = T;

    fn deref(&self) -> &Self::Target {
        &self.guard
    }
}

#[cfg(test)]
mod tests {
    // Install assert_no_alloc's allocator for this crate's unit-test binary;
    // it only forbids allocation inside `assert_no_alloc` zones, so the other
    // tests are unaffected. (The crate's default `disable_release` feature
    // makes the checks no-ops in release builds, hence the cfg.)
    #[cfg(debug_assertions)]
    #[global_allocator]
    static ALLOC: assert_no_alloc::AllocDisabler = assert_no_alloc::AllocDisabler;

    /// Creating and dereferencing a [`ComputedRef`] must not allocate: the
    /// samara guard lives inline in pointer-sized storage. The node is
    /// primed first so that its one-time evaluation happens outside the
    /// no-alloc zone (a user getter may allocate; that is not the guard's
    /// doing).
    #[test]
    fn computed_ref_creation_and_deref_do_not_allocate() {
        let c = super::computed(|_prev: Option<i32>| 42);
        assert_eq!(*c.read(), 42);

        assert_no_alloc::assert_no_alloc(|| {
            for _ in 0..100 {
                // creation + deref + drop of the guard
                assert_eq!(*c.peek(), 42);
                assert_eq!(*c.read(), 42);
            }
        });
    }
}
