use syn::{
    AngleBracketedGenericArguments, Ident, Path, Result, Token,
    parse::{End, Parse, ParseStream},
};

// Fields are consumed by the #[reactive] generator (task 0004); the lib
// target constructs but never reads them until that lands.
#[allow(dead_code)]
pub(crate) struct ReactiveAttr {
    pub(crate) module_name: Ident,
    pub(crate) derived_paths: Vec<(Path, Option<AngleBracketedGenericArguments>)>,
}

impl Parse for ReactiveAttr {
    fn parse(input: ParseStream) -> Result<Self> {
        let module_name = input.parse::<Ident>()?;
        let mut derived_paths = vec![];
        loop {
            if !input.lookahead1().peek(End) {
                input.parse::<Token![,]>()?;
                let derived_path = input.parse::<Path>()?;
                let mut generics = None;
                if input.lookahead1().peek(Token![->]) {
                    input.parse::<Token![->]>()?;
                    generics = Some(input.parse::<AngleBracketedGenericArguments>()?);
                }
                derived_paths.push((derived_path, generics));
            } else {
                break;
            }
        }
        Ok(Self {
            module_name,
            derived_paths,
        })
    }
}

#[cfg(test)]
mod attr_reactive_tests {
    use super::*;
    use pretty_assertions::assert_eq;
    use quote::ToTokens;
    use syn::parse_str;

    #[test]
    fn module_only() {
        let attr: ReactiveAttr = parse_str("business").unwrap();
        assert_eq!(attr.module_name.to_string(), "business");
        assert!(attr.derived_paths.is_empty());
    }

    #[test]
    fn one_derived_with_generics() {
        let attr: ReactiveAttr =
            parse_str("business, business_derived -> <Data::Address>").unwrap();
        assert_eq!(attr.module_name.to_string(), "business");
        assert_eq!(attr.derived_paths.len(), 1);
        let (path, generics) = &attr.derived_paths[0];
        assert_eq!(
            path.segments.last().unwrap().ident.to_string(),
            "business_derived"
        );
        let generics = generics.as_ref().unwrap();
        let ts = generics.to_token_stream().to_string();
        assert!(ts.contains("Data"));
        assert!(ts.contains("Address"));
        assert_eq!(generics.args.len(), 1);
    }

    #[test]
    fn multiple_deriveds_mixed_generics() {
        let attr: ReactiveAttr =
            parse_str("business, business_derived -> <Data::Address>, business_tax").unwrap();
        assert_eq!(attr.derived_paths.len(), 2);
        assert_eq!(
            attr.derived_paths[0]
                .0
                .segments
                .last()
                .unwrap()
                .ident
                .to_string(),
            "business_derived"
        );
        assert!(attr.derived_paths[0].1.is_some());
        assert_eq!(
            attr.derived_paths[1]
                .0
                .segments
                .last()
                .unwrap()
                .ident
                .to_string(),
            "business_tax"
        );
        assert!(attr.derived_paths[1].1.is_none());
    }

    #[test]
    fn trailing_comma_is_an_error() {
        assert!(parse_str::<ReactiveAttr>("business,").is_err());
    }
}
