//! Reactive state: [`Signal`] and its borrow guards.
//!
//! Wraps `samara_signals::{Signal, SignalReadGuard, SignalWriteGuard, signal}`.

use crate::types::{Location, NodeKey};
use std::fmt::Debug;
use std::marker::PhantomData;
use std::ops::{AddAssign, Deref, DerefMut};

/// Whether a tracked read could register a dependency right now: samara
/// reports the active subscriber (the effect, computed, or scope node whose
/// evaluation is in flight), and `None` means no evaluation is running.
///
/// samara's tracking path consumes the read signal's dirty marker even when
/// no subscriber ends up registered (the marker feeds dependent memos' stale
/// checks). Reads performed outside any tracking context therefore go
/// through the untracked paths instead: they register nothing anyway, and
/// leaving the marker in place keeps dependent memos able to recompute.
#[inline]
fn tracking_active() -> bool {
    samara_signals::current_effect().is_some()
}

/// Reactive state container: reads are tracked by the active effect, writes
/// invalidate dependents. A cheap `Copy` handle; cloning only copies the
/// handle, never the value.
///
/// Wraps [`samara_signals::Signal`](https://github.com/wuzekang/samara).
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
    /// Read the current value, tracking it as a dependency and cloning it.
    ///
    /// Outside any effect context there is no subscriber to register, so the
    /// read is performed untracked. This matters: samara's tracked-read path
    /// consumes the signal's dirty marker even when nothing subscribes, which
    /// can leave a dependent memo unable to detect that its dependency
    /// changed. Wraps [`samara_signals::Signal::get`](https://github.com/wuzekang/samara).
    pub fn get(&self) -> T {
        if tracking_active() {
            self.inner.get()
        } else {
            self.inner.get_untracked()
        }
    }

    /// Read the current value without tracking a dependency, cloning it.
    ///
    /// Wraps [`samara_signals::Signal::get_untracked`](https://github.com/wuzekang/samara).
    pub fn get_untracked(&self) -> T {
        self.inner.get_untracked()
    }
}

impl<T: 'static> Signal<T> {
    /// Create a signal recording `caller` as its creation location. [`signal`]
    /// is the usual entry point and captures the caller automatically.
    ///
    /// Wraps [`samara_signals::Signal::new`](https://github.com/wuzekang/samara).
    pub fn new(initial: T, caller: Location) -> Self {
        Self::from_inner(samara_signals::Signal::new(initial, caller))
    }

    /// The raw node key identifying this signal.
    ///
    /// Wraps [`samara_signals::Signal::key`](https://github.com/wuzekang/samara).
    pub fn key(&self) -> NodeKey {
        NodeKey::from_inner(self.inner.key())
    }

    /// Whether this signal's node is still alive (not disposed with its
    /// owning scope).
    ///
    /// Wraps [`samara_signals::Signal::exists`](https://github.com/wuzekang/samara).
    pub fn exists(&self) -> bool {
        self.inner.exists()
    }

    /// Overwrite the value and notify dependents.
    ///
    /// Wraps [`samara_signals::Signal::set`](https://github.com/wuzekang/samara).
    pub fn set(&self, value: T) {
        self.inner.set(value);
    }

    /// Overwrite the value without notifying subscribers. Dependents keep
    /// stale results until something else invalidates them.
    ///
    /// Wraps [`samara_signals::Signal::set_silent`](https://github.com/wuzekang/samara).
    pub fn set_silent(&self, value: T) {
        self.inner.set_silent(value);
    }

    /// Location where this signal was created.
    ///
    /// Wraps [`samara_signals::Signal::created_at`](https://github.com/wuzekang/samara).
    pub fn created_at(&self) -> Location {
        self.inner.created_at()
    }

    /// Register this signal as a dependency of the active effect.
    ///
    /// Does nothing outside an effect context: with no active subscriber
    /// there is nothing to register, and samara's tracking path would
    /// otherwise consume the signal's dirty marker for nothing.
    ///
    /// Wraps [`samara_signals::Signal::track`](https://github.com/wuzekang/samara).
    pub fn track(&self) {
        if tracking_active() {
            self.inner.track();
        }
    }

    /// Borrow-check without tracking dependencies.
    ///
    /// Wraps [`samara_signals::Signal::peek`](https://github.com/wuzekang/samara).
    pub fn peek(&self) -> SignalReadGuard<'_, T> {
        SignalReadGuard {
            inner: self.inner.peek(),
            _marker: PhantomData,
        }
    }

    /// Borrow-check and track, returning a read guard that dereferences to
    /// the value.
    ///
    /// Outside any effect context the guard is untracked (a plain borrow
    /// check), because tracking there registers no dependency but still
    /// consumes the signal's dirty marker.
    ///
    /// Wraps [`samara_signals::Signal::read`](https://github.com/wuzekang/samara).
    pub fn read(&self) -> SignalReadGuard<'_, T> {
        if tracking_active() {
            SignalReadGuard {
                inner: self.inner.read(),
                _marker: PhantomData,
            }
        } else {
            self.peek()
        }
    }

    /// Acquire exclusive borrow, returning a write guard. Subscribers are
    /// notified when the guard is dropped.
    ///
    /// Wraps [`samara_signals::Signal::write`](https://github.com/wuzekang/samara).
    pub fn write(&self) -> SignalWriteGuard<'_, T> {
        SignalWriteGuard {
            inner: self.inner.write(),
            _marker: PhantomData,
        }
    }

    /// Borrow the value through a callback, without tracking a dependency
    /// and without cloning.
    ///
    /// Wraps [`samara_signals::Signal::with`](https://github.com/wuzekang/samara).
    pub fn with<O>(&self, f: impl FnOnce(&T) -> O) -> O {
        self.inner.with(f)
    }

    /// Mutate the value in place through `&mut T` and notify dependents;
    /// no clone needed, so the value type does not have to be `Clone`.
    ///
    /// Wraps [`samara_signals::Signal::update`](https://github.com/wuzekang/samara).
    pub fn update(&self, f: impl FnOnce(&mut T)) {
        self.inner.update(f);
    }
}

impl Signal<bool> {
    /// Flip the value and notify dependents.
    ///
    /// Wraps [`samara_signals::Signal::toggle`](https://github.com/wuzekang/samara).
    pub fn toggle(&self) {
        self.inner.toggle();
    }
}

impl AddAssign<i32> for Signal<i32> {
    fn add_assign(&mut self, rhs: i32) {
        self.update(|value| *value += rhs);
    }
}

/// Exclusive borrow of a signal's value; notifies subscribers when the guard
/// drops.
///
/// Wraps [`samara_signals::SignalWriteGuard`](https://github.com/wuzekang/samara).
pub struct SignalWriteGuard<'a, T> {
    inner: samara_signals::SignalWriteGuard<'a, T>,
    _marker: PhantomData<&'a mut T>,
}

impl<T> SignalWriteGuard<'_, T> {
    /// Acquire an exclusive borrow of the node identified by `node`,
    /// panicking if it is already borrowed. Subscribers are notified when
    /// the returned guard drops.
    ///
    /// Wraps [`samara_signals::SignalWriteGuard::new`](https://github.com/wuzekang/samara).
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
/// via [`SignalReadGuard::new_untracked`]). Dereferences to the value.
///
/// Guards are temporary by default: a guard bound to a local holds its
/// borrow until the end of the enclosing scope, so prefer expression form
/// or release it early. A held read guard blocks writes and panics with a
/// clear message.
///
/// Wraps [`samara_signals::SignalReadGuard`](https://github.com/wuzekang/samara).
pub struct SignalReadGuard<'a, T> {
    inner: samara_signals::SignalReadGuard<'a, T>,
    _marker: PhantomData<&'a T>,
}

impl<T> SignalReadGuard<'_, T> {
    /// Borrow the node identified by `node` for reading and track it as a
    /// dependency, panicking if it is currently borrowed for writing.
    ///
    /// Outside any effect context the guard is untracked: tracking there
    /// registers no dependency but still consumes the signal's dirty marker.
    ///
    /// Wraps [`samara_signals::SignalReadGuard::new`](https://github.com/wuzekang/samara).
    pub fn new(node: NodeKey) -> Self {
        if tracking_active() {
            Self {
                inner: samara_signals::SignalReadGuard::new(node.to_inner()),
                _marker: PhantomData,
            }
        } else {
            Self {
                inner: samara_signals::SignalReadGuard::new_untracked(node.to_inner()),
                _marker: PhantomData,
            }
        }
    }

    /// Borrow-check without registering a dependency.
    ///
    /// Wraps [`samara_signals::SignalReadGuard::new_untracked`](https://github.com/wuzekang/samara).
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
///
/// Wraps [`samara_signals::signal`](https://github.com/wuzekang/samara).
///
/// # Examples
///
/// ```
/// use rsconnect::{effect, signal};
///
/// let nolan_films = signal(vec!["Interstellar", "Inception", "The Dark Knight"]);
///
/// effect(move || {
///     println!("We have {} Nolan films", nolan_films.read().len());
/// });
/// // LOGS: We have 3 Nolan films
///
/// nolan_films.update(|films| films.push("Tenet"));
/// // LOGS: We have 4 Nolan films
/// ```
#[track_caller]
pub fn signal<T: 'static>(initial: T) -> Signal<T> {
    crate::dispose::note_thread_usage();
    Signal::from_inner(samara_signals::signal(initial))
}
