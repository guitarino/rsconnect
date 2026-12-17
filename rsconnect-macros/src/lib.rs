use proc_macro::TokenStream;

/// Placeholder procedural macro for the rsconnect-macros crate.
#[proc_macro]
pub fn placeholder(_input: TokenStream) -> TokenStream {
    "".parse().unwrap()
}
