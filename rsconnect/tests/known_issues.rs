//! Compile-failure demo for one of the concerns raised at 0006 completion.
//! It fails to compile with the current generator; the observed error is
//! quoted in the comment above it. Verified, then commented out so the
//! suite stays green - see the ignored token-level tests in
//! `rsconnect_macros/src/reactive_derived.rs` for the same concern without
//! the compilation noise.
//!
//! To re-verify the demo: uncomment it (and its scaffolding) and run
//! `cargo test -p rsconnect --test known_issues`.

// use rsconnect_macros::{reactive, reactive_derived};
//
// pub trait BusinessData: 'static {
//     type Address: ToString + PartialEq + 'static;
//     fn get_address(&self) -> Self::Address;
// }
//
// // Demo - minimal bounds: the trait declares only `ToString`,
// // mirroring the hand-written reference's public trait (test.rs has
// // `BusinessDerived<Address: ToString>`). Memoized outputs need
// // `T: PartialEq + 'static` for dirty checks, so the generated memos
// // cannot be built. Observed: error[E0277]: can't compare `Address` with
// // `Address` (the dirty-check comparison inside `rsconnect::memo`,
// // rsconnect/src/computed.rs). Desired: a clear macro error up front
// // (or the bound documented as a user contract).
// #[reactive(business_b, business_b_derived -> <Data::Address>)]
// struct BusinessB<Name: AsRef<str> + 'static, Data: BusinessData> {
//     pub name: Name,
//     pub data: Data,
// }
//
// #[reactive_derived(
//     business_b_derived,
//     business_b -> <Name: AsRef<str> + 'static, Data: BusinessData> -> <Data::Address>
// )]
// trait BusinessDerivedB<Address: ToString> {
//     fn address(&self) -> Address {
//         self.get_data().get_address()
//     }
// }
