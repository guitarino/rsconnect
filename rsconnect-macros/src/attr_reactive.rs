use syn::{AngleBracketedGenericArguments, Ident, Path};

// Fields are consumed by the #[reactive] generator (task 0004); during the
// stub phase they are constructed but never read.
#[allow(dead_code)]
pub(crate) struct ReactiveAttr {
    pub(crate) module_name: Ident,
    pub(crate) derived_paths: Vec<(Path, Option<AngleBracketedGenericArguments>)>,
}

impl syn::parse::Parse for ReactiveAttr {
    fn parse(_input: syn::parse::ParseStream) -> syn::Result<Self> {
        Err(syn::Error::new(
            proc_macro2::Span::call_site(),
            "ReactiveAttr parsing not implemented",
        ))
    }
}
