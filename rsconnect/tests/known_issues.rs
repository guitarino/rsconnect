//! Compile-failure demos for the concerns raised at 0006 completion.
//! Each section fails to compile with the current generator; the observed
//! error is quoted in the comment above it. Verified 2026-12-17, then
//! commented out so the suite stays green - see the ignored token-level
//! tests in `rsconnect_macros/src/reactive_derived.rs` for the same
//! concerns without the compilation noise.
//!
//! To re-verify a demo: uncomment it (and its scaffolding) and run
//! `cargo test -p rsconnect --test known_issues`.

// use rsconnect_macros::{reactive, reactive_derived};
//
// pub trait BusinessData: 'static {
//     type Address: ToString + PartialEq + 'static;
//     fn get_address(&self) -> Self::Address;
// }
//
// #[reactive(business_a, business_a_derived -> <Data::Address>)]
// struct BusinessA<Name: AsRef<str> + 'static, Data: BusinessData> {
//     pub name: Name,
//     pub data: Data,
// }
//
// // Demo (a) - naming-convention mismatch: the trait's type parameter is
// // named `Addr`, but BusinessData's associated type is `Address`. The
// // generator derives the Struct::new binding from the passed-arg path's
// // last segment (`Address`) on BOTH sides, emitting
// // `BusinessData<Address = Address>` - and `Address` is not in scope
// // there (the parameter in scope is `Addr`).
// // Observed: error[E0425]: cannot find type `Address` in this scope, at
// // the `Data: BusinessData<Address = Address>` bound of the generated
// // `Struct::new`. Desired: `BusinessData<Address = Addr>`.
// #[reactive_derived(
//     business_a_derived,
//     business_a -> <Name: AsRef<str> + 'static, Data: BusinessData> -> <Data::Address>
// )]
// trait BusinessDerivedA<Addr: ToString + PartialEq> {
//     fn address(&self) -> Addr {
//         self.get_data().get_address()
//     }
// }
//
// #[reactive(business_b, business_b_derived -> <Data::Address>)]
// struct BusinessB<Name: AsRef<str> + 'static, Data: BusinessData> {
//     pub name: Name,
//     pub data: Data,
// }
//
// // Demo (b) - minimal bounds: the trait declares only `ToString`,
// // mirroring the hand-written reference's public trait (test.rs has
// // `BusinessDerived<Address: ToString>`). Memoized outputs need
// // `T: PartialEq + 'static` for dirty checks, so the generated memos
// // cannot be built. Observed: error[E0277]: can't compare `Address` with
// // `Address` (the dirty-check comparison inside `rsconnect::memo`,
// // rsconnect/src/computed.rs). Desired: a clear macro error up front
// // (or the bound documented as a user contract).
// #[reactive_derived(
//     business_b_derived,
//     business_b -> <Name: AsRef<str> + 'static, Data: BusinessData> -> <Data::Address>
// )]
// trait BusinessDerivedB<Address: ToString> {
//     fn address(&self) -> Address {
//         self.get_data().get_address()
//     }
// }
