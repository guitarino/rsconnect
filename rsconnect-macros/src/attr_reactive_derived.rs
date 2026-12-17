use syn::{AngleBracketedGenericArguments, Generics, Ident, Path};

// Fields are consumed by the #[reactive_derived] generator (tasks 0005/0006);
// during the stub phase they are constructed but never read.
#[allow(dead_code)]
pub(crate) struct ReactiveDerivedAttr {
    pub(crate) derived_module_name: Ident,
    pub(crate) reactive_paths: Vec<(
        Path,
        Option<Generics>,
        Option<AngleBracketedGenericArguments>,
    )>,
}

impl syn::parse::Parse for ReactiveDerivedAttr {
    fn parse(_input: syn::parse::ParseStream) -> syn::Result<Self> {
        Err(syn::Error::new(
            proc_macro2::Span::call_site(),
            "ReactiveDerivedAttr parsing not implemented",
        ))
    }
}
