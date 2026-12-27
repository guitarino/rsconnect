//! Lazily evaluated derived values: [`Computed`] and [`ComputedRef`].
//!
//! Wraps `samara_signals::{Computed, computed, memo}`.
//!
//! Note: samara exports its `ComputedRef` guard type, so [`ComputedRef`]
//! stores it directly. The guard is a thin `NodeKey` wrapper, so guards stay
//! nameable (they can appear in type positions and struct fields) and
//! creation involves no heap allocation. No `unsafe` is involved in this
//! crate.

use crate::remote::{create_signal, register_remote_cleanup, register_tracker};
use crate::types::{Location, NodeKey};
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

impl<T> Clone for Computed<T> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<T> Copy for Computed<T> {}

impl<T: 'static> Computed<T> {
    pub(crate) fn from_inner(inner: samara_signals::Computed<T>) -> Self {
        let key = NodeKey::from_inner(inner.key());
        // Tracked-read closure for `read_signal_by_key`: samara offers no
        // key-based computed tracking, so the typed handle is captured here.
        // Registered before `create_signal`: a remote's own effect runs
        // immediately and reads back.
        register_tracker(key, move || inner.track());
        register_remote_cleanup(key);
        create_signal(key);
        Self { inner }
    }

    /// Create a computed whose getter receives the previous value as
    /// `Option<T>` (`None` before the first evaluation), recording the
    /// caller's location as its creation location. The [`computed`] function
    /// is the usual entry point.
    ///
    /// Wraps [`samara_signals::Computed::new`](https://github.com/wuzekang/samara).
    #[track_caller]
    pub fn new<F>(getter: F) -> Self
    where
        F: Fn(Option<T>) -> T + 'static,
    {
        Self::from_inner(samara_signals::Computed::new(getter))
    }

    /// The raw node key identifying this computed.
    ///
    /// Wraps [`samara_signals::Computed::key`](https://github.com/wuzekang/samara).
    pub fn key(&self) -> NodeKey {
        NodeKey::from_inner(self.inner.key())
    }

    /// Whether this computed's node is still alive (not disposed with its
    /// owning scope).
    ///
    /// Wraps [`samara_signals::Computed::exists`](https://github.com/wuzekang/samara).
    pub fn exists(&self) -> bool {
        self.inner.exists()
    }

    /// Location where this computed was created.
    ///
    /// Wraps [`samara_signals::Computed::created_at`](https://github.com/wuzekang/samara).
    pub fn created_at(&self) -> Location {
        self.inner.created_at()
    }

    /// Register this computed as a dependency of the active effect.
    ///
    /// Wraps [`samara_signals::Computed::track`](https://github.com/wuzekang/samara).
    pub fn track(&self) {
        self.inner.track();
        crate::remote::read_signal(self.key());
    }

    /// Track and borrow the current value; the returned [`ComputedRef`]
    /// dereferences to it.
    ///
    /// Wraps [`samara_signals::Computed::read`](https://github.com/wuzekang/samara).
    pub fn read(&self) -> ComputedRef<'_, T> {
        let key = self.key();
        let guard = ComputedRef {
            inner: self.inner.read(),
        };
        crate::remote::read_signal(key);
        guard
    }

    /// Read the current value without subscribing to it; refreshes lazily
    /// if dirty.
    ///
    /// Wraps [`samara_signals::Computed::peek`](https://github.com/wuzekang/samara).
    pub fn peek(&self) -> ComputedRef<'_, T> {
        ComputedRef {
            inner: self.inner.peek(),
        }
    }

    /// Run `f` with a shared reference to the current value, tracking this
    /// computed as a dependency of the active subscriber.
    ///
    /// Wraps [`samara_signals::Computed::with`](https://github.com/wuzekang/samara).
    pub fn with<O>(&self, f: impl FnOnce(&T) -> O) -> O {
        let output = self.inner.with(f);
        crate::remote::read_signal(self.key());
        output
    }

    /// Run `f` with a shared reference to the current value without tracking
    /// a dependency.
    ///
    /// Wraps [`samara_signals::Computed::with_untracked`](https://github.com/wuzekang/samara).
    pub fn with_untracked<O>(&self, f: impl FnOnce(&T) -> O) -> O {
        self.inner.with_untracked(f)
    }
}

impl<T: 'static + Clone> Computed<T> {
    /// Read the current value (tracked), cloning it.
    ///
    /// Wraps [`samara_signals::Computed::get`](https://github.com/wuzekang/samara).
    pub fn get(&self) -> T {
        let value = self.inner.get();
        crate::remote::read_signal(self.key());
        value
    }

    /// Read the current value without tracking a dependency, cloning it.
    ///
    /// Wraps [`samara_signals::Computed::get_untracked`](https://github.com/wuzekang/samara).
    pub fn get_untracked(&self) -> T {
        self.inner.get_untracked()
    }
}

impl<T: PartialEq + 'static> Computed<T> {
    /// Create a memo at the caller's location; it propagates only when the
    /// result differs from the previous one. The [`memo`] function is the
    /// usual entry point.
    ///
    /// Wraps [`samara_signals::Computed::memo`](https://github.com/wuzekang/samara).
    #[track_caller]
    pub fn memo<F>(getter: F) -> Self
    where
        F: Fn() -> T + 'static,
    {
        Self::from_inner(samara_signals::Computed::memo(getter))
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
/// stored in struct fields. Dropping it releases the read borrow it took on
/// the computed; it is a read view, not a dependency subscription. While a
/// guard is held, the computed cannot recompute: drop the guard before
/// changing a dependency (recomputing against a live guard panics).
///
/// Wraps [`samara_signals::ComputedRef`](https://github.com/wuzekang/samara):
/// the guard is samara's own thin `NodeKey` wrapper, stored directly, so
/// creating one involves no heap allocation.
pub struct ComputedRef<'a, T> {
    inner: samara_signals::ComputedRef<'a, T>,
}

impl<T: 'static> Deref for ComputedRef<'_, T> {
    type Target = T;

    fn deref(&self) -> &Self::Target {
        &self.inner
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
    /// samara guard is a thin `NodeKey` wrapper stored inline. The node is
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
