//! Opaque wrapper types for samara's graph keys.
//!
//! samara's `NodeKey`/`LinkKey` identify nodes inside the thread-local
//! reactive graph. We wrap them so that no samara type crosses our public
//! API boundary; the inner keys are private and only used for delegation.

/// In debug builds, samara tracks creation locations; in release they are
/// zero-sized. Mirrors samara's internal definition (which is not exported
/// by samara itself), so our `#[track_caller]`-style constructors and
/// `created_at` accessors remain nameable without leaking samara types.
#[cfg(debug_assertions)]
pub type Location = &'static std::panic::Location<'static>;

/// See [`Location`] (debug builds).
#[cfg(not(debug_assertions))]
pub type Location = ();

/// Opaque identifier of a reactive node (signal, computed, effect, scope).
///
/// Keys are only meaningful within the thread-local graph that created them.
///
/// Wraps [`samara_signals::NodeKey`](https://github.com/wuzekang/samara).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct NodeKey(samara_signals::NodeKey);

impl NodeKey {
    pub(crate) fn from_inner(inner: samara_signals::NodeKey) -> Self {
        Self(inner)
    }
    pub(crate) fn to_inner(self) -> samara_signals::NodeKey {
        self.0
    }
}

/// Opaque identifier of a dependency link between two reactive nodes.
///
/// Like [`NodeKey`], meaningful only within the thread-local graph that
/// created it. Unlike [`NodeKey`], it has no default value: a link key only
/// exists once samara creates the link. Wraps
/// [`samara_signals::LinkKey`](https://github.com/wuzekang/samara).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct LinkKey(samara_signals::LinkKey);

impl LinkKey {
    #[allow(dead_code)]
    pub(crate) fn from_inner(inner: samara_signals::LinkKey) -> Self {
        Self(inner)
    }
    #[allow(dead_code)]
    pub(crate) fn to_inner(self) -> samara_signals::LinkKey {
        self.0
    }
}
