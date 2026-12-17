//! Lazily evaluated derived values: [`Computed`] and [`ComputedRef`].
//!
//! Wraps `samara_signals::{Computed, computed, memo}`.
//!
//! Note: samara does not export its `ComputedRef` guard type — it is only
//! reachable through `Computed::read`/`peek`. samara's guards are stateless
//! pointer factories (each deref re-reads the node's storage), so our
//! [`ComputedRef`] holds the `Computed` itself and re-borrows on deref,
//! which behaves identically without naming any samara type.

use crate::types::Location;
use std::marker::PhantomData;
use std::ops::Deref;

/// Derived value recomputed from its dependencies.
///
/// Use [`Computed::memo`] (or the [`memo`] function) for values that only
/// propagate when the result actually changes (`PartialEq`).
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
        Self { inner: self.inner }
    }
}

impl<T> Copy for Computed<T> {}

impl<T: 'static> Computed<T> {
    pub fn new<F>(getter: F, caller: Location) -> Self
    where
        F: Fn(Option<T>) -> T + 'static,
    {
        Self::from_inner(samara_signals::Computed::new(getter, caller))
    }

    /// Register this computed as a dependency of the active effect.
    pub fn track(&self) {
        self.inner.track();
    }

    /// Track and borrow the current value.
    pub fn read(&self) -> ComputedRef<'_, T> {
        self.inner.track();
        ComputedRef {
            computed: *self,
            _marker: PhantomData,
        }
    }

    /// Read the current value without subscribing to it; refreshes lazily
    /// if dirty.
    pub fn peek(&self) -> ComputedRef<'_, T> {
        ComputedRef {
            computed: *self,
            _marker: PhantomData,
        }
    }

    /// Pointer to the node's current value storage, refreshing it if dirty
    /// without tracking. The pointer targets graph-owned storage; callers
    /// must not hold it across disposal of the owning scope.
    fn peek_ptr(&self) -> *const T {
        // samara's guard type is not nameable outside the crate, but its
        // value is: deref it here and hand out the underlying pointer.
        let tmp = self.inner.peek();
        let r: &T = &tmp;
        r as *const T
    }
}

impl<T: 'static + Clone> Computed<T> {
    /// Read the current value (tracked), cloning it.
    pub fn get(&self) -> T {
        self.inner.get()
    }
}

impl<T: PartialEq + 'static> Computed<T> {
    pub fn memo<F>(getter: F, caller: Location) -> Self
    where
        F: Fn() -> T + 'static,
    {
        Self::from_inner(samara_signals::Computed::memo(getter, caller))
    }
}

/// Create a memo: a computed that only propagates when its value changes.
#[track_caller]
pub fn memo<T, F>(getter: F) -> Computed<T>
where
    T: PartialEq + 'static,
    F: Fn() -> T + 'static,
{
    Computed::from_inner(samara_signals::memo(getter))
}

/// Create a computed from a getter receiving the previous value.
#[track_caller]
pub fn computed<T, F>(getter: F) -> Computed<T>
where
    T: 'static,
    F: Fn(Option<T>) -> T + 'static,
{
    Computed::from_inner(samara_signals::computed(getter))
}

/// Borrowed view of a computed's current value.
pub struct ComputedRef<'a, T> {
    computed: Computed<T>,
    _marker: PhantomData<&'a T>,
}

impl<T: 'static> Deref for ComputedRef<'_, T> {
    type Target = T;

    fn deref(&self) -> &Self::Target {
        // Refresh-if-dirty without tracking, then hand out a reference into
        // the node's storage. The pointer targets storage owned by the
        // reactive graph, which outlives this deref — the same guarantee
        // samara's own guards rely on when they return `&*value`.
        unsafe { &*self.computed.peek_ptr() }
    }
}
