//! Lazily evaluated derived values: [`Computed`].
//!
//! Wraps `samara_signals::{Computed, computed, memo}`.
//!
//! Note: samara does not export its `ComputedRef` guard type — it is only
//! reachable through `Computed::read`/`peek`, and its methods (including
//! `Deref`) live on that type. We therefore return it behind an
//! `impl Deref<Target = T>` boundary: no samara name appears in our public
//! API, the value is fully usable via inference (exactly like samara's own
//! ergonomics), and samara's own deref logic is reused — no unsafe needed.
//! The trade-off, inherited from samara: computed guards cannot be named
//! in type positions or stored in struct fields.

use crate::types::Location;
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
        *self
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
    ///
    /// The returned guard derefs to `T`; its concrete type is samara's
    /// unexported `ComputedRef`, so it can only be used via inference.
    pub fn read(&self) -> impl Deref<Target = T> + '_ {
        self.inner.read()
    }

    /// Read the current value without subscribing to it; refreshes lazily
    /// if dirty. Same inference-only usage as [`Computed::read`].
    pub fn peek(&self) -> impl Deref<Target = T> + '_ {
        self.inner.peek()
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
