//! Reactive state: [`Signal`] and its borrow guards.
//!
//! Wraps `samara_signals::{Signal, SignalReadGuard, SignalWriteGuard, signal}`.

use crate::types::{Location, NodeKey};
use std::fmt::Debug;
use std::marker::PhantomData;
use std::ops::{AddAssign, Deref, DerefMut};

/// Reactive state container: reads are tracked by the active effect, writes
/// invalidate dependents.
pub struct Signal<T> {
    inner: samara_signals::Signal<T>,
}

impl<T> Signal<T> {
    pub(crate) fn from_inner(inner: samara_signals::Signal<T>) -> Self {
        Self { inner }
    }
}

impl<T> Debug for Signal<T> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Signal").finish_non_exhaustive()
    }
}

impl<T> Clone for Signal<T> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<T> Copy for Signal<T> {}

impl<T: 'static + Clone> Signal<T> {
    /// Read the current value, tracking it as a dependency.
    pub fn get(&self) -> T {
        self.inner.get()
    }

    /// Read the current value without tracking a dependency.
    pub fn get_untracked(&self) -> T {
        self.inner.get_untracked()
    }
}

impl<T: 'static> Signal<T> {
    pub fn new(initial: T, caller: Location) -> Self {
        Self::from_inner(samara_signals::Signal::new(initial, caller))
    }

    /// The raw node key identifying this signal.
    pub fn key(&self) -> NodeKey {
        NodeKey::from_inner(self.inner.key())
    }

    /// Whether this signal's node is still alive (not disposed with its
    /// owning scope).
    pub fn exists(&self) -> bool {
        self.inner.exists()
    }

    pub fn set(&self, value: T) {
        self.inner.set(value);
    }

    /// Overwrite the value WITHOUT notifying subscribers. Dependents keep
    /// stale results until something else invalidates them.
    pub fn set_silent(&self, value: T) {
        self.inner.set_silent(value);
    }

    /// Location where this signal was created.
    pub fn created_at(&self) -> Location {
        self.inner.created_at()
    }

    /// Register this signal as a dependency of the active effect.
    pub fn track(&self) {
        self.inner.track();
    }

    /// Borrow-check without tracking dependencies.
    pub fn peek(&self) -> SignalReadGuard<'_, T> {
        SignalReadGuard {
            inner: self.inner.peek(),
            _marker: PhantomData,
        }
    }

    /// Borrow-check and track, returning a read guard.
    pub fn read(&self) -> SignalReadGuard<'_, T> {
        SignalReadGuard {
            inner: self.inner.read(),
            _marker: PhantomData,
        }
    }

    /// Acquire exclusive borrow, returning a write guard. Subscribers are
    /// notified when the guard is dropped.
    pub fn write(&self) -> SignalWriteGuard<'_, T> {
        SignalWriteGuard {
            inner: self.inner.write(),
            _marker: PhantomData,
        }
    }

    pub fn with<O>(&self, f: impl FnOnce(&T) -> O) -> O {
        self.inner.with(f)
    }

    pub fn update(&self, f: impl FnOnce(&mut T)) {
        self.inner.update(f);
    }
}

impl Signal<bool> {
    pub fn toggle(&self) {
        self.inner.toggle();
    }
}

impl AddAssign<i32> for Signal<i32> {
    fn add_assign(&mut self, rhs: i32) {
        self.update(|value| *value += rhs);
    }
}

/// Exclusive borrow of a signal's value; notifies subscribers on drop.
pub struct SignalWriteGuard<'a, T> {
    inner: samara_signals::SignalWriteGuard<'a, T>,
    _marker: PhantomData<&'a mut T>,
}

impl<T> SignalWriteGuard<'_, T> {
    pub fn new(node: NodeKey) -> Self {
        Self {
            inner: samara_signals::SignalWriteGuard::new(node.to_inner()),
            _marker: PhantomData,
        }
    }
}

impl<T: 'static> Deref for SignalWriteGuard<'_, T> {
    type Target = T;

    fn deref(&self) -> &Self::Target {
        &self.inner
    }
}

impl<T: 'static> DerefMut for SignalWriteGuard<'_, T> {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.inner
    }
}

/// Shared borrow of a signal's value; tracks a dependency (unless created
/// via [`SignalReadGuard::new_untracked`]).
pub struct SignalReadGuard<'a, T> {
    inner: samara_signals::SignalReadGuard<'a, T>,
    _marker: PhantomData<&'a T>,
}

impl<T> SignalReadGuard<'_, T> {
    pub fn new(node: NodeKey) -> Self {
        Self {
            inner: samara_signals::SignalReadGuard::new(node.to_inner()),
            _marker: PhantomData,
        }
    }

    /// Borrow-check without registering a dependency.
    pub fn new_untracked(node: NodeKey) -> Self {
        Self {
            inner: samara_signals::SignalReadGuard::new_untracked(node.to_inner()),
            _marker: PhantomData,
        }
    }
}

impl<T: 'static> Deref for SignalReadGuard<'_, T> {
    type Target = T;

    fn deref(&self) -> &Self::Target {
        &self.inner
    }
}

/// Create a new reactive signal.
#[track_caller]
pub fn signal<T: 'static>(initial: T) -> Signal<T> {
    crate::dispose::note_thread_usage();
    Signal::from_inner(samara_signals::signal(initial))
}
