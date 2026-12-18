use syn::{
    AngleBracketedGenericArguments, Generics, Ident, Path, Result, Token,
    parse::{End, Parse, ParseStream},
};

// Fields are consumed by the #[reactive_derived] generator (tasks 0005/0006);
// the lib target constructs but never reads them until that lands.
#[allow(dead_code)]
pub(crate) struct ReactiveDerivedAttr {
    pub(crate) derived_module_name: Ident,
    pub(crate) reactive_paths: Vec<(
        Path,
        Option<Generics>,
        Option<AngleBracketedGenericArguments>,
    )>,
}

impl Parse for ReactiveDerivedAttr {
    fn parse(input: ParseStream) -> Result<Self> {
        let derived_module_name = input.parse::<Ident>()?;
        let mut reactive_paths = vec![];
        loop {
            if !input.lookahead1().peek(End) {
                input.parse::<Token![,]>()?;
                let reactive_path = input.parse::<Path>()?;
                let mut reactive_generics = None;
                let mut passed_generics = None;
                if input.lookahead1().peek(Token![->]) {
                    input.parse::<Token![->]>()?;
                    let reactive_generics_exists = !input.lookahead1().peek(Token![->]);
                    if reactive_generics_exists {
                        reactive_generics = Some(input.parse::<Generics>()?);
                    }
                    if !reactive_generics_exists || input.lookahead1().peek(Token![->]) {
                        input.parse::<Token![->]>()?;
                        passed_generics = Some(input.parse::<AngleBracketedGenericArguments>()?);
                    }
                }
                reactive_paths.push((reactive_path, reactive_generics, passed_generics));
            } else {
                break;
            }
        }
        Ok(Self {
            derived_module_name,
            reactive_paths,
        })
    }
}

#[cfg(test)]
mod attr_reactive_derived_tests {
    use super::*;
    use pretty_assertions::assert_eq;
    use quote::ToTokens;
    use syn::parse_str;

    #[test]
    fn full_form() {
        let attr: ReactiveDerivedAttr = parse_str(
            "business_derived, business -> <Name: AsRef<str> + 'static, Data: BusinessData> -> <Data::Address>",
        )
        .unwrap();
        assert_eq!(attr.derived_module_name.to_string(), "business_derived");
        assert_eq!(attr.reactive_paths.len(), 1);
        let (path, generics, passed) = &attr.reactive_paths[0];
        assert_eq!(path.segments.last().unwrap().ident.to_string(), "business");
        let generics = generics.as_ref().unwrap();
        assert_eq!(generics.params.len(), 2);
        let passed = passed.as_ref().unwrap();
        let ts = passed.to_token_stream().to_string();
        assert!(ts.contains("Data"));
        assert!(ts.contains("Address"));
        assert_eq!(passed.args.len(), 1);
    }

    #[test]
    fn no_generics_at_all() {
        let attr: ReactiveDerivedAttr = parse_str("business_derived, business").unwrap();
        assert_eq!(attr.derived_module_name.to_string(), "business_derived");
        assert_eq!(attr.reactive_paths.len(), 1);
        assert!(attr.reactive_paths[0].1.is_none());
        assert!(attr.reactive_paths[0].2.is_none());
    }

    #[test]
    fn single_brackets_parse_as_parent_generics() {
        // Old-code behavior: a single <...> after the first -> is parsed as
        // the parent-generics slot; the passed-generics slot needs its own ->.
        let attr: ReactiveDerivedAttr = parse_str("business_derived, business -> <Name>").unwrap();
        assert!(attr.reactive_paths[0].1.is_some());
        assert!(attr.reactive_paths[0].2.is_none());
    }

    #[test]
    fn single_brackets_that_are_not_generics_is_an_error() {
        // <Data::Address> is not a valid generic parameter list, so the
        // single-bracket form rejects it (old-code behavior, mirrored).
        assert!(
            parse_str::<ReactiveDerivedAttr>("business_derived, business -> <Data::Address>")
                .is_err()
        );
    }

    #[test]
    fn multiple_reactive_paths() {
        let attr: ReactiveDerivedAttr = parse_str(
            "business_derived, business -> <Name: AsRef<str>, Data: BusinessData> -> <Data::Address>, sales",
        )
        .unwrap();
        assert_eq!(attr.reactive_paths.len(), 2);
        assert!(attr.reactive_paths[0].1.is_some());
        assert!(attr.reactive_paths[0].2.is_some());
        assert_eq!(
            attr.reactive_paths[1]
                .0
                .segments
                .last()
                .unwrap()
                .ident
                .to_string(),
            "sales"
        );
        assert!(attr.reactive_paths[1].1.is_none());
        assert!(attr.reactive_paths[1].2.is_none());
    }

    #[test]
    fn trailing_comma_is_an_error() {
        assert!(parse_str::<ReactiveDerivedAttr>("business_derived,").is_err());
    }
}
