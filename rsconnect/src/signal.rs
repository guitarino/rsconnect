//! Reactive state: [`Signal`] and its borrow guards.
//!
//! Wraps `samara_signals::{Signal, SignalReadGuard, SignalWriteGuard, signal}`.

use crate::remote::{create_signal, register_remote_cleanup, register_tracker};
use crate::types::{Location, NodeKey};
use std::cell::RefCell;
use std::collections::HashMap;
use std::fmt::Debug;
use std::marker::PhantomData;
use std::ops::{AddAssign, Deref, DerefMut};

thread_local! {
    /// Outstanding guards per signal node, enforcing plain Rust borrow rules
    /// at the rsconnect layer across every guard kind: shared borrows stack
    /// (`reads` counts [`SignalReadGuard`]s), while an exclusive write borrow
    /// (`writes`, held by either a [`SignalWriteGuard`] or a
    /// [`SignalUnsafeWriteGuard`]) excludes everything else. samara's own
    /// borrow state only sees the guards it hands out itself. It knows nothing
    /// about unchecked writes (which register no `WRITING` borrow) and allows
    /// stacked read borrows, so this registry is what makes exclusivity
    /// explicit for every guard kind.
    static ACTIVE_BORROWS: RefCell<HashMap<NodeKey, BorrowCounts>> = RefCell::new(HashMap::new());
}

/// Outstanding guard counts for one signal node.
#[derive(Default)]
struct BorrowCounts {
    /// Outstanding shared read borrows ([`SignalReadGuard`]); they stack, so
    /// this can exceed 1.
    reads: usize,
    /// Outstanding exclusive write borrows ([`SignalWriteGuard`] or
    /// [`SignalUnsafeWriteGuard`]); at most one. While nonzero, no guard of
    /// any kind may be acquired on the node.
    writes: usize,
}

/// Panics if `key` is borrowed in any way: read guards stack onto each other,
/// but an exclusive write of either kind excludes everything else. It records
/// nothing (check-only), so a panic leaves the registry clean. Exclusive
/// acquisitions call this *before* touching samara, so every cross-kind
/// conflict is reported by this registry rather than incidentally by samara's
/// borrow state.
fn ensure_can_write(key: NodeKey) {
    ACTIVE_BORROWS.with(|borrows| {
        if let Some(counts) = borrows.borrow().get(&key) {
            if counts.reads > 0 {
                panic!(
                    "cannot borrow a signal as writable while a read guard is already \
                     outstanding for it; drop the read guard first"
                );
            }
            if counts.writes > 0 {
                panic!(
                    "cannot borrow a signal as writable while a write guard is already \
                     outstanding for it; drop the write guard first"
                );
            }
        }
    });
}

/// Records an outstanding shared read borrow for `key`, panicking if an
/// exclusive write is already outstanding (reads stack onto each other, never
/// onto a write). The check runs before anything is recorded, so a panic leaves
/// the registry untouched. Call after the underlying samara borrow has been
/// acquired, so a samara-side panic (dead node, conflict) also leaves nothing
/// recorded.
fn acquire_read(key: NodeKey) {
    ACTIVE_BORROWS.with(|borrows| {
        let mut borrows = borrows.borrow_mut();
        if let Some(counts) = borrows.get(&key)
            && counts.writes > 0
        {
            panic!(
                "cannot borrow a signal as readable while a write guard is already \
                 outstanding for it; drop the write guard first"
            );
        }
        borrows.entry(key).or_default().reads += 1;
    });
}

/// Records an outstanding exclusive write borrow for `key`. Call after the
/// underlying samara borrow/pin has been acquired, so a samara-side panic
/// leaves nothing recorded; [`ensure_can_write`] should already have validated
/// the node (this re-validates as a backstop and panics before recording on any
/// conflict).
fn acquire_write(key: NodeKey) {
    ensure_can_write(key);
    ACTIVE_BORROWS.with(|borrows| {
        borrows.borrow_mut().entry(key).or_default().writes += 1;
    });
}

/// Releases one shared read borrow for `key`. Tolerant of an absent entry (a
/// no-op). The count cannot underflow: a read guard only exists after
/// [`acquire_read`] recorded it, and no exclusive write can be acquired while
/// that read is outstanding.
fn release_read(key: NodeKey) {
    ACTIVE_BORROWS.with(|borrows| {
        let mut borrows = borrows.borrow_mut();
        if let Some(counts) = borrows.get_mut(&key) {
            counts.reads -= 1;
            if counts.reads == 0 && counts.writes == 0 {
                borrows.remove(&key);
            }
        }
    });
}

/// Releases one exclusive write borrow for `key`. Tolerant of an absent entry
/// (a no-op). The count cannot underflow: [`ensure_can_write`] allows at most
/// one exclusive write outstanding, so a live write guard implies `writes > 0`
/// here.
fn release_write(key: NodeKey) {
    ACTIVE_BORROWS.with(|borrows| {
        let mut borrows = borrows.borrow_mut();
        if let Some(counts) = borrows.get_mut(&key) {
            counts.writes -= 1;
            if counts.reads == 0 && counts.writes == 0 {
                borrows.remove(&key);
            }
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
        let value = self.inner.get();
        crate::remote::read_signal(self.key());
        value
    }

    /// Read the current value without tracking a dependency, cloning it.
    ///
    /// Wraps [`samara_signals::Signal::get_untracked`](https://github.com/wuzekang/samara).
    pub fn get_untracked(&self) -> T {
        self.inner.get_untracked()
    }
}

impl<T: 'static> Signal<T> {
    pub(crate) fn from_inner(inner: samara_signals::Signal<T>) -> Self {
        let key = NodeKey::from_inner(inner.key());
        // Tracked-read closure for `read_signal_by_key`: the type-erased
        // equivalent of what `Signal::read` does for this node. Registered
        // before `create_signal`: a remote's own effect runs immediately and
        // reads back.
        register_tracker(key, move || {
            let _guard: SignalReadGuard<'_, ()> = SignalReadGuard::new(key);
        });
        register_remote_cleanup(key);
        create_signal(key);
        Self { inner }
    }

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
        crate::remote::read_signal(self.key());
    }

    /// Borrow-check without tracking dependencies.
    ///
    /// Wraps [`samara_signals::Signal::peek`](https://github.com/wuzekang/samara).
    pub fn peek(&self) -> SignalReadGuard<'_, T> {
        let key = self.key();
        SignalReadGuard::from_inner(key, self.inner.peek())
    }

    /// Borrow-check and track, returning a read guard that dereferences to
    /// the value.
    ///
    /// Wraps [`samara_signals::Signal::read`](https://github.com/wuzekang/samara).
    pub fn read(&self) -> SignalReadGuard<'_, T> {
        let key = self.key();
        let guard = SignalReadGuard::from_inner(key, self.inner.read());
        crate::remote::read_signal(key);
        guard
    }

    /// Acquire exclusive borrow, returning a write guard. Subscribers are
    /// notified when the guard is dropped.
    ///
    /// Wraps [`samara_signals::Signal::write`](https://github.com/wuzekang/samara).
    pub fn write(&self) -> SignalWriteGuard<'_, T> {
        let key = self.key();
        // Validate exclusivity before samara so the borrow registry, not
        // samara's incidental `READ_MASK` conflict, reports cross-kind clashes.
        ensure_can_write(key);
        SignalWriteGuard::from_inner(key, self.inner.write())
    }

    /// Borrow the value through a callback and track it as a dependency,
    /// without cloning. Use [`Signal::with_untracked`] to borrow without
    /// tracking.
    ///
    /// Wraps [`samara_signals::Signal::with`](https://github.com/wuzekang/samara).
    pub fn with<O>(&self, f: impl FnOnce(&T) -> O) -> O {
        let output = self.inner.with(f);
        crate::remote::read_signal(self.key());
        output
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
    /// guard's lifetime. The guard is exclusive: creating it panics while any
    /// [`SignalReadGuard`], [`SignalWriteGuard`], or other unchecked write is
    /// outstanding for the same node.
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
/// The guard is **exclusive**: creating it panics if any [`SignalReadGuard`],
/// [`SignalWriteGuard`], or another unchecked write is already outstanding for
/// the same node. rsconnect's per-node borrow registry enforces that rule
/// explicitly across every guard kind; samara's own borrow state only sees the
/// guards it hands out itself (it knows nothing about unchecked writes and
/// allows stacked reads), so it cannot enforce exclusivity on its own.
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
    //
    // Held as a raw samara borrow on purpose: it is an internal liveness pin,
    // not a user-visible guard, so it stays out of rsconnect's borrow registry
    // (which would otherwise make the node look read-borrowed by its own
    // exclusive write).
    _read_guard: samara_signals::SignalReadGuard<'a, T>,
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
    /// holds a raw samara read borrow for its whole lifetime (deliberately
    /// unregistered in rsconnect's borrow registry, since it is an internal
    /// liveness pin rather than a user-visible guard): it registers no
    /// `WRITING` borrow (so it triggers neither samara's write-conflict panic
    /// nor a dependent notification) but pins `READ_MASK`, so a concurrent
    /// disposal defers the slot free (`PENDING_REMOVE`) instead of freeing and
    /// reusing the slot underneath the raw pointer.
    ///
    /// Writes through the guard do not notify dependents (like
    /// [`Signal::set_silent`]).
    ///
    /// The guard is exclusive: this panics if any [`SignalReadGuard`],
    /// [`SignalWriteGuard`], or other unchecked write is already outstanding
    /// for the node.
    ///
    /// # Safety
    ///
    /// The caller must uphold the guard's aliasing contract for as long as
    /// the guard lives:
    ///
    /// - the value must not be touched through any other means. Guard-based
    ///   access is enforced at runtime: creating any [`SignalReadGuard`],
    ///   [`SignalWriteGuard`], or another unchecked write while this guard
    ///   lives panics. Direct accessors (`get`, `get_untracked`, `set`,
    ///   `set_silent`, `update`, `with`, `with_untracked`, `track`) are *not*
    ///   checked and remain a caller obligation;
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
        // Explicit exclusivity: no guard of any kind may be outstanding for
        // this node. Checked before anything is recorded, so a caught panic
        // leaves the registry clean.
        let key = signal.key();
        ensure_can_write(key);
        // Acquire the held read pin FIRST: it gen-checks that the node is live
        // and pins `READ_MASK` so disposal defers the slot free (`PENDING_REMOVE`)
        // instead of freeing/reusing the slot underneath the escaped pointer.
        // It may panic on a disposed/reused node; nothing has been recorded yet,
        // so unwinding leaves no stale state.
        let _read_guard = samara_signals::SignalReadGuard::new_untracked(key.to_inner());
        // Record the exclusive write at the rsconnect layer (no `WRITING`
        // borrow, so no dependent read-panic and no notification).
        acquire_write(key);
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
        // Release the exclusive write registration; the held `_read_guard` then
        // releases its shared pin (and frees any `PENDING_REMOVE` slot) via its
        // own `Drop`. No dependent notification is sent.
        release_write(self.key);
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
/// rsconnect's per-node borrow registry enforces plain Rust borrow rules across
/// every guard kind: while this exclusive write lives, creating a
/// [`SignalReadGuard`] or a [`SignalUnsafeWriteGuard`] for the same node
/// panics, and conversely, the constructors below panic while an exclusive
/// write of either kind is outstanding. Read borrows, by contrast, stack.
///
/// Wraps [`samara_signals::SignalWriteGuard`](https://github.com/wuzekang/samara).
pub struct SignalWriteGuard<'a, T> {
    inner: samara_signals::SignalWriteGuard<'a, T>,
    key: NodeKey,
    _marker: PhantomData<&'a mut T>,
}

impl<T> SignalWriteGuard<'_, T> {
    /// Acquire an exclusive borrow of the node identified by `node`,
    /// panicking if it is already borrowed. Subscribers are notified when
    /// the returned guard drops.
    ///
    /// Wraps [`samara_signals::SignalWriteGuard::new`](https://github.com/wuzekang/samara).
    pub fn new(node: NodeKey) -> Self {
        // Validate exclusivity before samara so the borrow registry reports
        // cross-kind clashes (e.g. an outstanding unchecked write) explicitly.
        ensure_can_write(node);
        let inner = samara_signals::SignalWriteGuard::new(node.to_inner());
        Self::from_inner(node, inner)
    }
}

impl<'a, T> SignalWriteGuard<'a, T> {
    /// Wraps an already-acquired samara write borrow and records it in the
    /// borrow registry. Used by [`Signal::write`] and `new`, which acquire
    /// through the signal handle / node key before wrapping.
    fn from_inner(key: NodeKey, inner: samara_signals::SignalWriteGuard<'a, T>) -> Self {
        acquire_write(key);
        Self {
            inner,
            key,
            _marker: PhantomData,
        }
    }
}

impl<T> Drop for SignalWriteGuard<'_, T> {
    fn drop(&mut self) {
        release_write(self.key);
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
/// Read borrows stack (shared), but they exclude exclusive writes: rsconnect's
/// per-node borrow registry rejects creating a [`SignalWriteGuard`] or a
/// [`SignalUnsafeWriteGuard`] for the node while any read guard is outstanding,
/// and the constructors below panic while an exclusive write of either kind
/// lives.
///
/// Wraps [`samara_signals::SignalReadGuard`](https://github.com/wuzekang/samara).
pub struct SignalReadGuard<'a, T> {
    inner: samara_signals::SignalReadGuard<'a, T>,
    key: NodeKey,
    _marker: PhantomData<&'a T>,
}

impl<T> SignalReadGuard<'_, T> {
    /// Borrow the node identified by `node` for reading and track it as a
    /// dependency, panicking if it is currently borrowed for writing.
    ///
    /// Wraps [`samara_signals::SignalReadGuard::new`](https://github.com/wuzekang/samara).
    pub fn new(node: NodeKey) -> Self {
        let inner = samara_signals::SignalReadGuard::new(node.to_inner());
        Self::from_inner(node, inner)
    }

    /// Borrow-check without registering a dependency.
    ///
    /// Wraps [`samara_signals::SignalReadGuard::new_untracked`](https://github.com/wuzekang/samara).
    pub fn new_untracked(node: NodeKey) -> Self {
        let inner = samara_signals::SignalReadGuard::new_untracked(node.to_inner());
        Self::from_inner(node, inner)
    }
}

impl<'a, T> SignalReadGuard<'a, T> {
    /// Wraps an already-acquired samara read borrow and records it in the
    /// borrow registry. Used by [`Signal::read`] / [`Signal::peek`] and by the
    /// node-key constructors above, all of which acquire before wrapping.
    fn from_inner(key: NodeKey, inner: samara_signals::SignalReadGuard<'a, T>) -> Self {
        acquire_read(key);
        Self {
            inner,
            key,
            _marker: PhantomData,
        }
    }
}

impl<T> Drop for SignalReadGuard<'_, T> {
    fn drop(&mut self) {
        release_read(self.key);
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

/// Track the node identified by `key` (signal or computed) as a dependency
/// of the active effect, without naming its value type. Does nothing if the
/// node is dead or cannot currently be borrowed (the underlying panic is
/// caught, and it resolves before anything is recorded, so nothing is left
/// behind).
pub fn read_signal_by_key(key: NodeKey) {
    crate::remote::track_node(key);
}
