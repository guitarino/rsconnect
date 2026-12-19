//! Lazily evaluated derived values: [`Computed`] and [`ComputedRef`].
//!
//! Wraps `samara_signals::{Computed, computed, memo}`.
//!
//! Note: samara does not export its `ComputedRef` guard type — it is only
//! reachable through `Computed::read`/`peek`. To keep our guards nameable
//! (so they can appear in type positions and struct fields) without the
//! per-guard heap allocation of a `Box<dyn>` adapter, [`ComputedRef`] holds
//! the `Computed` and re-derives a reference into the node's value storage
//! on each deref. This mirrors what samara's own guard does internally; the
//! single `unsafe` expression is documented with its full safety contract
//! below.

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
    crate::dispose::note_thread_usage();
    Computed::from_inner(samara_signals::memo(getter))
}

/// Create a computed from a getter receiving the previous value.
#[track_caller]
pub fn computed<T, F>(getter: F) -> Computed<T>
where
    T: 'static,
    F: Fn(Option<T>) -> T + 'static,
{
    crate::dispose::note_thread_usage();
    Computed::from_inner(samara_signals::computed(getter))
}

/// Borrowed view of a computed's current value.
///
/// Nameable like any other guard type: it can be bound, passed around, and
/// stored in struct fields. Dropping it releases nothing (the borrow bookkeeping
/// lives in samara's node); it is a pure read view.
pub struct ComputedRef<'a, T> {
    computed: Computed<T>,
    _marker: PhantomData<&'a T>,
}

impl<T: 'static> ComputedRef<'_, T> {
    /// Pointer to the node's current value storage, refreshed if dirty and
    /// without registering a dependency.
    fn value_ptr(&self) -> *const T {
        // samara's guard type is not nameable outside its crate, but its
        // value is: peek() returns it, inference lets us deref it here, and
        // we keep only the raw pointer to the underlying storage. The
        // intermediate borrow ends with this function.
        let tmp = self.computed.inner.peek();
        let r: &T = &tmp;
        r as *const T
    }
}

impl<T: 'static> Deref for ComputedRef<'_, T> {
    type Target = T;

    fn deref(&self) -> &Self::Target {
        // SAFETY:
        //
        // `value_ptr` points into the computed node's value storage, owned by
        // samara's thread-local reactive graph (heap storage inside its
        // slotmap) — not a stack temporary. Samara's own unexported guard
        // performs exactly this operation: its `Deref` fetches the value from
        // node storage and returns `&*value`; guards are stateless and re-read
        // storage on every deref. We rely on three properties:
        //
        // 1. Liveness: `value_ptr` re-resolves the node on EVERY deref via
        //    samara's lookup, which panics on a disposed node ("Computed
        //    accessed after cleanup"). A `ComputedRef` used after its owning
        //    scope was disposed therefore panics with a clear message rather
        //    than reading freed memory; the pointer is always derived fresh
        //    from a node that is alive at deref time.
        // 2. No concurrent mutation or free: the reactive graph is
        //    thread-local and every handle is `!Send`/`!Sync` (samara pins
        //    handles to their creating thread via a `PhantomData<*const ()>`
        //    marker, mirrored by our `_marker`). Nothing can mutate or free
        //    the storage between `value_ptr` and this deref.
        // 3. The intermediate borrow inside `value_ptr` ends there; only a
        //    raw pointer into graph-owned storage crosses the boundary, and
        //    that storage outlives the deref as long as the node lives
        //    (property 1).
        //
        // Known hazard (identical to samara's own guards): a `&T` obtained
        // from a deref must not be held across disposal of the owning scope.
        // Our `'a` is a PhantomData marker, not an enforced borrow, exactly
        // as in samara.
        unsafe { &*self.value_ptr() }
    }
}
