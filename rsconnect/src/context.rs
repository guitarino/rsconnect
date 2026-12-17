//! Typed, scope-aware dependency injection (context).
//!
//! Wraps `samara_signals::{has_context, has_local_context, provide_context,
//! use_context}`.

/// Provide a context value in the current scope, visible to all child
/// scopes via [`use_context`]. Each type can have only one context value at
/// a time; re-providing the same type overwrites the previous value.
pub fn provide_context<T: 'static>(value: T) {
    samara_signals::provide_context(value);
}

/// Use a context value from the current or any parent scope, walking up the
/// parent chain. Returns `None` if no context of the requested type exists.
pub fn use_context<T: 'static + Clone>() -> Option<T> {
    samara_signals::use_context()
}

/// Check if a context of the given type exists in the current or any parent
/// scope.
pub fn has_context<T: 'static>() -> bool {
    samara_signals::has_context::<T>()
}

/// Check whether the current scope ITSELF provides a context of this type,
/// without walking to parents.
pub fn has_local_context<T: 'static>() -> bool {
    samara_signals::has_local_context::<T>()
}
