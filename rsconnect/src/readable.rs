//! Common read interface over reactive sources.
//!
//! Wraps `samara_signals::Readable`.

use crate::computed::Computed;
use crate::signal::Signal;

/// Common read-only reactive source interface implemented by [`Signal<T>`]
/// and [`Computed<T>`].
///
/// Use `impl Readable<Value = T>` in functions or components that accept
/// either a writable signal or a derived value without caring which one the
/// caller passes.
///
/// Wraps [`samara_signals::Readable`](https://github.com/wuzekang/samara).
///
/// # Examples
///
/// ```
/// use rsconnect::{Readable, memo, signal};
///
/// fn read_twice(src: impl Readable<Value = i32>) -> i32 {
///     src.get() + src.with(|v| *v)
/// }
///
/// let s = signal(3);
/// let c = memo(move || s.get() * 2);
///
/// assert_eq!(read_twice(s), 6);
/// assert_eq!(read_twice(c), 12);
/// ```
pub trait Readable {
    /// The underlying value type stored in this reactive source.
    type Value: 'static;

    /// Register this source as a dependency of the active subscriber without
    /// reading its value.
    fn track(&self);

    /// Run `f` with a shared reference to the current value, tracking this
    /// source as a dependency of the active subscriber.
    fn with<O>(&self, f: impl FnOnce(&Self::Value) -> O) -> O;

    /// Run `f` with a shared reference to the current value without tracking.
    fn with_untracked<O>(&self, f: impl FnOnce(&Self::Value) -> O) -> O;

    /// Clone and return the current value, tracking this source as a
    /// dependency of the active subscriber.
    fn get(&self) -> Self::Value
    where
        Self::Value: Clone,
    {
        self.with(Clone::clone)
    }

    /// Clone and return the current value without tracking.
    fn get_untracked(&self) -> Self::Value
    where
        Self::Value: Clone,
    {
        self.with_untracked(Clone::clone)
    }
}

impl<T: 'static> Readable for Signal<T> {
    type Value = T;

    fn track(&self) {
        Signal::track(self)
    }

    fn with<O>(&self, f: impl FnOnce(&Self::Value) -> O) -> O {
        Signal::with(self, f)
    }

    fn with_untracked<O>(&self, f: impl FnOnce(&Self::Value) -> O) -> O {
        Signal::with_untracked(self, f)
    }
}

impl<T: 'static> Readable for Computed<T> {
    type Value = T;

    fn track(&self) {
        Computed::track(self)
    }

    fn with<O>(&self, f: impl FnOnce(&Self::Value) -> O) -> O {
        Computed::with(self, f)
    }

    fn with_untracked<O>(&self, f: impl FnOnce(&Self::Value) -> O) -> O {
        Computed::with_untracked(self, f)
    }
}
