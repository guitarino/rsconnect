//! Bridge trait connecting macro-generated reactive objects with their
//! derived-value structs.
//!
//! Derived memos must capture **weak** handles to their owning reactive
//! object: the reactive graph (owned by samara's thread-local system) holds
//! the memo getter closures, so a strong `Rc` capture would keep the owning
//! object alive through the graph itself. Such an object could then only be
//! dropped during thread-local destruction, where any call back into the
//! reactive system (e.g. `Scope::dispose`) panics with an `AccessError`.
//!
//! The trait is generic over the concrete reactive object so that the
//! macro-generated derived constructors (which are shared across multiple
//! reactive impl paths) can downgrade/upgrade without naming private data
//! types. The `reactive` macro implements it once per reactive struct, using
//! the `ReactiveWeak` handle it emits next to `Reactive`.
//!
//! Note that effects are a different matter: an effect closure capturing a
//! strong `Reactive` clone keeps the object alive by design. If such an
//! effect is never disposed, the object's last reference dies at thread exit;
//! the rsconnect thread-exit cleanup (see the `dispose` module) then tears
//! down the whole graph while the reactive system is still alive, so no
//! panic occurs.

/// Weak-reference bridge between a reactive object and its derived memos.
///
/// Implemented by every macro-generated reactive object (see the `reactive`
/// attribute of `rsconnect_macros`). Derived memos capture weak handles
/// through it, so the reactive graph never keeps an owning object alive.
pub trait ReactiveSource: Sized {
    /// The weak handle type of this reactive object.
    type Weak;

    /// Creates a weak handle that does not keep this object alive.
    fn downgrade(&self) -> Self::Weak;

    /// Reconstructs the object from a weak handle, if it is still alive.
    fn from_weak(weak: &Self::Weak) -> Option<Self>;
}
