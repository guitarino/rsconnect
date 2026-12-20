//! Typed, scope-aware dependency injection (context).
//!
//! Wraps `samara_signals::{has_context, has_local_context, provide_context,
//! use_context}`.

/// Provide a context value in the current scope, visible to all child
/// scopes via [`use_context`]. Each type can have only one context value at
/// a time; re-providing the same type overwrites the previous value.
///
/// Wraps [`samara_signals::provide_context`](https://github.com/wuzekang/samara).
///
/// # Examples
///
/// ```
/// use rsconnect::{provide_context, scope, use_context};
///
/// scope(|| {
///     provide_context(7i32);
///
///     scope(|| {
///         assert_eq!(use_context::<i32>(), Some(7)); // child scopes see the context
///     });
/// });
///
/// assert_eq!(use_context::<i32>(), None); // gone with the scope
/// ```
pub fn provide_context<T: 'static>(value: T) {
    samara_signals::provide_context(value);
}

/// Use a context value from the current or any parent scope, walking up the
/// parent chain. Returns `None` if no context of the requested type exists.
///
/// Wraps [`samara_signals::use_context`](https://github.com/wuzekang/samara).
pub fn use_context<T: 'static + Clone>() -> Option<T> {
    samara_signals::use_context()
}

/// Check if a context of the given type exists in the current or any parent
/// scope.
///
/// Wraps [`samara_signals::has_context`](https://github.com/wuzekang/samara).
pub fn has_context<T: 'static>() -> bool {
    samara_signals::has_context::<T>()
}

/// Check whether the current scope itself provides a context of this type,
/// without walking to parents.
///
/// Wraps [`samara_signals::has_local_context`](https://github.com/wuzekang/samara).
pub fn has_local_context<T: 'static>() -> bool {
    samara_signals::has_local_context::<T>()
}
