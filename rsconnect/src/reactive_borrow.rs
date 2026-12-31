//! Borrow-guard machinery for mutating nested reactive structs.
//!
//! A reactive struct may hold another reactive struct as a field; the
//! nested object keeps its own signals, memos and scope. Changing the
//! nested object's fields through the ordinary `change_<field>` path of the
//! outer struct would run the change inside the outer field signal's
//! `update`, holding its write borrow while the nested writes notify:
//! dependents that read the outer signal mid-write then panic unless the
//! whole mutation is batched.
//!
//! The guard machinery here offers the alternative: [`ReactiveBorrowGuard`]
//! wraps the outer field signal of a nested reactive object, and
//! [`ReactiveBorrowGuard::into_borrow`] turns it into the nested object's
//! borrow type (its `AsBorrow::Borrow`), on which the only available
//! operations are the change methods for the nested object's *own* fields.
//! Those methods reach the nested object through
//! [`Signal::get_mut_unchecked`](crate::Signal::get_mut_unchecked), an
//! explicitly unsafe mutable borrow that registers no `WRITING` borrow (so it
//! triggers neither samara's write-conflict panic nor a dependent notification)
//! but does pin a shared read borrow that keeps the value slot alive across a
//! concurrent disposal, and the [`change_reactive_inner_field!`] macro is the only
//! sanctioned way to use it; the `rsconnect_macros` reactive attribute emits it
//! internally.
//!
//! Because `Signal` is a `Copy` handle into samara's storage, the borrow
//! types hold the handle by value: unlike guard APIs over owned storage,
//! nothing here needs a lifetime tying the borrow to the outer object.

/// Bridge trait connecting a reactive object with the borrow type used to
/// mutate its fields from outside.
///
/// Implemented by every macro-generated reactive object (see the `reactive`
/// attribute of `rsconnect_macros`): [`ReactiveBorrowGuard::into_borrow`]
/// names the nested object's borrow type through it, so the generic guard
/// never has to know the concrete type.
pub trait AsBorrow
where
    Self: Sized,
{
    /// The borrow type of this reactive object: exposes change methods for
    /// the object's own fields and nothing else.
    type Borrow;

    /// Creates the borrow type from a handle to the signal that stores the
    /// object. `Signal` is `Copy`, so the handle is taken by value.
    fn as_borrow(inner: crate::Signal<Self>) -> Self::Borrow;
}

/// Safe handle around the field signal of a nested reactive object.
///
/// Created by the macro-generated `get_mut_<field>` methods; converting it
/// with [`ReactiveBorrowGuard::into_borrow`] yields the nested object's
/// [`AsBorrow::Borrow`], on which only its own field change methods exist.
/// The handle is `Copy`-cheap: it holds the signal handle by value, never
/// the value itself, and borrowing it registers no bookkeeping.
pub struct ReactiveBorrowGuard<T> {
    inner: crate::Signal<T>,
}

impl<T> ReactiveBorrowGuard<T> {
    /// Creates the guard around the signal storing the nested reactive
    /// object.
    pub fn new(inner: &crate::Signal<T>) -> Self {
        Self { inner: *inner }
    }

    /// Consumes the guard, returning the nested object's borrow type.
    pub fn into_borrow(self) -> <T as AsBorrow>::Borrow
    where
        T: AsBorrow,
    {
        <T as AsBorrow>::as_borrow(self.inner)
    }
}

/// Unsafe access boundary over the signal handle held by a borrow type.
///
/// Implemented by every macro-generated `ReactiveBorrow`; the only caller
/// of `get_inner` is the [`change_reactive_inner_field!`](crate::change_reactive_inner_field) macro, which the
/// `rsconnect_macros` reactive attribute emits for the borrow type's field
/// change methods. Nothing else should implement or call it.
pub trait ReactiveUnsafeInner<T> {
    /// Returns the inner signal handle.
    ///
    /// # Safety
    ///
    /// The caller must use the returned handle only through
    /// [`crate::Signal::get_mut_unchecked`] and must uphold that method's
    /// safety contract: the nested object's node stays alive, and its field
    /// signal is not accessed through any other means while the unchecked
    /// guard lives.
    unsafe fn get_inner(&mut self) -> &mut T;
}

/// The only safe way to change a nested reactive object's field through a
/// borrow type: reaches the object via the unsafe
/// [`ReactiveUnsafeInner::get_inner`] + [`crate::Signal::get_mut_unchecked`] pair,
/// then calls the object's own (safe, notifying) field change method.
///
/// Used internally by the `rsconnect_macros` reactive attribute; not
/// intended for hand-written code.
///
/// `$borrowed_item` is the borrow type (`ReactiveBorrow`), `$change_method`
/// is the nested object's field change method (e.g. `change_items_sold`),
/// and `$change_fn` is the change closure passed to it.
#[macro_export]
macro_rules! change_reactive_inner_field {
    ($borrowed_item:ident, $change_method:ident, $change_fn:ident) => {
        unsafe { $crate::ReactiveUnsafeInner::get_inner($borrowed_item).get_mut_unchecked() }
            .$change_method($change_fn)
    };
}
