//! Reactive state: [`Signal`] and its borrow guards.
//!
//! Wraps `samara_signals::{Signal, SignalReadGuard, SignalWriteGuard, signal}`.

use crate::types::{Location, NodeKey};
use std::cell::RefCell;
use std::collections::HashSet;
use std::fmt::Debug;
use std::marker::PhantomData;
use std::ops::{AddAssign, Deref, DerefMut};

thread_local! {
    /// Node keys with an outstanding [`SignalUnsafeWriteGuard`]. Enforces that
    /// at most one unchecked mutable access exists per signal node at a time,
    /// without using samara's `WRITING` borrow state, so enforcement causes no
    /// dependent read-panic and no signal notification.
    static ACTIVE_UNCHECKED_WRITES: RefCell<HashSet<NodeKey>> = RefCell::new(HashSet::new());
}

/// Registers an outstanding unchecked write for `key`, panicking if one is
/// already outstanding (enforces single-access exclusivity per node).
fn acquire_unchecked_write(key: NodeKey) {
    let inserted = ACTIVE_UNCHECKED_WRITES.with(|writes| writes.borrow_mut().insert(key));
    if !inserted {
        panic!(
            "an unchecked mutable borrow is already outstanding for this signal; \
             drop it before borrowing again"
        );
    }
}

/// Releases the unchecked-write registration for `key`. Tolerant of an absent
/// key (a no-op).
fn release_unchecked_write(key: NodeKey) {
    ACTIVE_UNCHECKED_WRITES.with(|writes| {
        writes.borrow_mut().remove(&key);
    });
}

/// Panics if `key` has an outstanding unchecked mutable borrow, enforcing that
/// an exclusive unchecked write cannot be mixed with checked reads/writes. The
/// empty-set fast path keeps the common case (no outstanding unchecked guards)
/// cheap.
fn ensure_no_unchecked_write(key: NodeKey) {
    ACTIVE_UNCHECKED_WRITES.with(|writes| {
        let writes = writes.borrow();
        if !writes.is_empty() && writes.contains(&key) {
            panic!("cannot access a signal with an outstanding unchecked mutable borrow");
        }
    });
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
    /// Wraps [`samara_signals::Signal::get`](https://github.com/wuzekang/samara).
    pub fn get(&self) -> T {
        self.inner.get()
    }

    /// Read the current value without tracking a dependency, cloning it.
    ///
    /// Wraps [`samara_signals::Signal::get_untracked`](https://github.com/wuzekang/samara).
    pub fn get_untracked(&self) -> T {
        self.inner.get_untracked()
    }
}

impl<T: 'static> Signal<T> {
    /// Create a signal, recording the caller's location as its creation
    /// location. [`signal`] is the usual entry point.
    ///
    /// Wraps [`samara_signals::Signal::new`](https://github.com/wuzekang/samara).
    #[track_caller]
    pub fn new(initial: T) -> Self {
        Self::from_inner(samara_signals::Signal::new(initial))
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
    /// Wraps [`samara_signals::Signal::track`](https://github.com/wuzekang/samara).
    pub fn track(&self) {
        self.inner.track();
    }

    /// Borrow-check without tracking dependencies.
    ///
    /// Wraps [`samara_signals::Signal::peek`](https://github.com/wuzekang/samara).
    pub fn peek(&self) -> SignalReadGuard<'_, T> {
        ensure_no_unchecked_write(self.key());
        SignalReadGuard {
            inner: self.inner.peek(),
            _marker: PhantomData,
        }
    }

    /// Borrow-check and track, returning a read guard that dereferences to
    /// the value.
    ///
    /// Wraps [`samara_signals::Signal::read`](https://github.com/wuzekang/samara).
    pub fn read(&self) -> SignalReadGuard<'_, T> {
        ensure_no_unchecked_write(self.key());
        SignalReadGuard {
            inner: self.inner.read(),
            _marker: PhantomData,
        }
    }

    /// Acquire exclusive borrow, returning a write guard. Subscribers are
    /// notified when the guard is dropped.
    ///
    /// Wraps [`samara_signals::Signal::write`](https://github.com/wuzekang/samara).
    pub fn write(&self) -> SignalWriteGuard<'_, T> {
        ensure_no_unchecked_write(self.key());
        SignalWriteGuard {
            inner: self.inner.write(),
            _marker: PhantomData,
        }
    }

    /// Borrow the value through a callback and track it as a dependency,
    /// without cloning. Use [`Signal::with_untracked`] to borrow without
    /// tracking.
    ///
    /// Wraps [`samara_signals::Signal::with`](https://github.com/wuzekang/samara).
    pub fn with<O>(&self, f: impl FnOnce(&T) -> O) -> O {
        self.inner.with(f)
    }

    /// Borrow the value through a callback without tracking a dependency
    /// and without cloning.
    ///
    /// Wraps [`samara_signals::Signal::with_untracked`](https://github.com/wuzekang/samara).
    pub fn with_untracked<O>(&self, f: impl FnOnce(&T) -> O) -> O {
        self.inner.with_untracked(f)
    }

    /// Mutate the value in place through `&mut T` and notify dependents;
    /// no clone needed, so the value type does not have to be `Clone`.
    ///
    /// Wraps [`samara_signals::Signal::update`](https://github.com/wuzekang/samara).
    pub fn update(&self, f: impl FnOnce(&mut T)) {
        self.inner.update(f);
    }

    /// Borrow the value mutably **without** an exclusive (`WRITING`) borrow,
    /// as a [`SignalUnsafeWriteGuard`]: the convenience getter over
    /// [`SignalUnsafeWriteGuard::new`], which holds the pointer-grabbing
    /// mechanism and the full safety contract. The guard also pins a shared
    /// read borrow so the value slot stays alive (and un-reusable) for the
    /// guard's lifetime.
    ///
    /// Writes through the returned guard do not notify dependents (like
    /// [`Signal::set_silent`]).
    ///
    /// # Safety
    ///
    /// Same obligations as [`SignalUnsafeWriteGuard::new`]: the signal's
    /// node must not be disposed, and the value must not be touched through
    /// any other means while the guard lives. Violating either is undefined
    /// behavior. The macro-generated reactive objects use this through
    /// `crate::change_reactive_inner_field!`, the only sanctioned access
    /// path; see [`ReactiveBorrowGuard`](crate::ReactiveBorrowGuard).
    pub unsafe fn get_mut_unchecked(&self) -> SignalUnsafeWriteGuard<'_, T> {
        // SAFETY: forwarded to the caller of `get_mut_unchecked`, which
        // upholds the same contract (see `SignalUnsafeWriteGuard::new`).
        unsafe { SignalUnsafeWriteGuard::new(self) }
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

/// Exclusive borrow of a signal's value that registers no `WRITING` borrow:
/// unlike [`SignalWriteGuard`], acquiring it neither trips samara's
/// write-conflict check nor notifies subscribers when it drops. Writes through
/// it are silent, like [`Signal::set_silent`]; dependents observe the new value
/// on later reads.
///
/// For safety it *does* hold a shared read borrow for its whole lifetime (see
/// the `_read_guard` field): that keeps the value slot alive across a concurrent
/// disposal (samara defers the slot free via `PENDING_REMOVE` while any borrow
/// is active) and validates liveness/generation at acquisition, so the raw
/// pointer it derefs through cannot be aliased by a reused slot.
///
/// Created through [`SignalUnsafeWriteGuard::new`], which is `unsafe` because
/// the guard aliases the value outside samara's exclusive-borrow discipline.
///
/// Wraps the value storage behind [`samara_signals::Signal`] without
/// samara's exclusive-guard machinery (samara exposes no unchecked mutable
/// accessor).
pub struct SignalUnsafeWriteGuard<'a, T> {
    // A held, untracked read borrow on the signal's node. It validates
    // liveness/generation at acquisition (a disposed or reused node fails
    // samara's gen-checked resolve and panics here), and it pins `READ_MASK`
    // so that disposing the node while this guard lives marks the slot
    // `PENDING_REMOVE` and *defers* freeing it until the guard drops. The raw
    // `ptr` below therefore cannot be aliased by a reused slot for as long as
    // this guard is alive.
    _read_guard: SignalReadGuard<'a, T>,
    ptr: *mut T,
    key: NodeKey,
    _marker: PhantomData<&'a mut T>,
}

impl<T: 'static> SignalUnsafeWriteGuard<'_, T> {
    /// Borrow the signal's value mutably **without** an exclusive (`WRITING`)
    /// borrow, while keeping the value slot alive.
    ///
    /// samara exposes no unchecked mutable accessor (every public path
    /// registers a borrow that is held until its guard drops), so this grabs
    /// a raw pointer to the value through [`Signal::with_untracked`], whose
    /// read pin is released when the call returns, and the guard derefs
    /// through it. To keep that escaped pointer from dangling, the guard also
    /// holds a [`SignalReadGuard::new_untracked`] read borrow for its whole
    /// lifetime: it registers no `WRITING` borrow (so it triggers neither samara's
    /// write-conflict panic nor a dependent notification) but pins
    /// `READ_MASK`, so a concurrent disposal defers the slot free
    /// (`PENDING_REMOVE`) instead of freeing and reusing the slot underneath
    /// the raw pointer.
    ///
    /// Writes through the guard do not notify dependents (like
    /// [`Signal::set_silent`]).
    ///
    /// # Safety
    ///
    /// The caller must uphold the guard's aliasing contract for as long as
    /// the guard lives:
    ///
    /// - the value must not be touched through any other means: no
    ///   `read`/`peek`/`write`/`with`/`update`/`set` on this signal beyond the
    ///   guard's own held read borrow, and no other unchecked guard over it;
    /// - no `WRITING` borrow may be acquired on this signal while the guard
    ///   lives (samara panics on such a conflict, which is the intended guard:
    ///   it blocks replacing or re-borrowing the field mid-change).
    ///
    /// Disposal of the node is *safe* while the guard lives: samara defers the
    /// slot free via `PENDING_REMOVE`. Violating the aliasing obligations above
    /// is undefined behavior. The macro-generated reactive
    /// objects use this through `crate::change_reactive_inner_field!`, the
    /// only sanctioned access path; see [`ReactiveBorrowGuard`](crate::ReactiveBorrowGuard).
    pub unsafe fn new(signal: &Signal<T>) -> Self {
        // Acquire the held read borrow FIRST: it gen-checks that the node is
        // live and pins `READ_MASK` so disposal defers the slot free
        // (`PENDING_REMOVE`) instead of freeing/reusing the slot underneath
        // the escaped pointer.
        let key = signal.key();
        // Validate liveness/generation and pin `READ_MASK` so disposal defers
        // the slot free (`PENDING_REMOVE`) instead of freeing/reusing it.
        let _read_guard = SignalReadGuard::new_untracked(key);
        // Enforce single-access exclusivity for this node at the rsconnect
        // layer (no `WRITING` borrow, so no dependent read-panic / notification).
        acquire_unchecked_write(key);
        // The closure's `&T` is pinned only for the call; casting to a raw
        // pointer escapes it. The held read guard above keeps the slot alive,
        // so the escaped pointer stays valid until this guard drops.
        let ptr = signal.with_untracked(|value| value as *const T as *mut T);
        Self {
            _read_guard,
            ptr,
            key,
            _marker: PhantomData,
        }
    }
}

impl<T> Deref for SignalUnsafeWriteGuard<'_, T> {
    type Target = T;

    fn deref(&self) -> &Self::Target {
        unsafe { &*self.ptr }
    }
}

impl<T> DerefMut for SignalUnsafeWriteGuard<'_, T> {
    fn deref_mut(&mut self) -> &mut Self::Target {
        unsafe { &mut *self.ptr }
    }
}

impl<T> Drop for SignalUnsafeWriteGuard<'_, T> {
    fn drop(&mut self) {
        // Release the single-access registration; the held `_read_guard` then
        // releases its shared borrow (and frees any `PENDING_REMOVE` slot) via
        // its own `Drop`. No dependent notification is sent.
        release_unchecked_write(self.key);
    }
}

// The raw pointer stays valid because the held read borrow pins the slot: a
// disposal marks it `PENDING_REMOVE` and defers freeing until this guard drops,
// so the slot cannot be reused underneath it. Aliasing beyond that contract is
// governed by `SignalUnsafeWriteGuard::new`.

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
    /// Wraps [`samara_signals::SignalReadGuard::new`](https://github.com/wuzekang/samara).
    pub fn new(node: NodeKey) -> Self {
        Self {
            inner: samara_signals::SignalReadGuard::new(node.to_inner()),
            _marker: PhantomData,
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
