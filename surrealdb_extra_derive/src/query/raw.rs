//! Expansion of `raw!`: a `format!`-like literal whose placeholders become
//! the bound variables of a `Raw`.

use proc_macro2::{Span, TokenStream as TokenStream2};
use quote::quote;
use syn::ext::IdentExt;
use syn::parse::{Parse, ParseStream};
use syn::{Error, Expr, Ident, LitStr, Result, Token};

/// The reserved prefix of the variables the builder generates.
const RESERVED_PREFIX: &str = "qb_";

/// The macro input: the text, then `name = value` arguments.
pub(crate) struct RawInput {
    text: LitStr,
    arguments: Vec<NamedArgument>,
}

struct NamedArgument {
    name: Ident,
    value: Expr,
}

impl Parse for RawInput {
    fn parse(input: ParseStream<'_>) -> Result<Self> {
        let text: LitStr = input.parse()?;
        let mut arguments = Vec::new();
        while !input.is_empty() {
            input.parse::<Token![,]>()?;
            if input.is_empty() {
                break;
            }
            if !(input.peek(Ident::peek_any) && input.peek2(Token![=]) && !input.peek2(Token![==]))
            {
                let positional: Expr = input.parse()?;
                return Err(Error::new_spanned(
                    positional,
                    "name the argument: `name = value`",
                ));
            }
            let name = Ident::parse_any(input)?;
            input.parse::<Token![=]>()?;
            let value: Expr = input.parse()?;
            arguments.push(NamedArgument { name, value });
        }
        Ok(Self { text, arguments })
    }
}

/// The text with each `{name}` turned into `$name` and each `{{`, `}}` into
/// one brace, and the placeholder names in order of first use.
struct Template {
    sql: String,
    names: Vec<String>,
}

impl Template {
    fn parse(text: &LitStr) -> Result<Self> {
        let source = text.value();
        let mut sql = String::with_capacity(source.len());
        let mut names: Vec<String> = Vec::new();
        let mut characters = source.chars().peekable();
        while let Some(character) = characters.next() {
            match character {
                '{' if characters.peek() == Some(&'{') => {
                    characters.next();
                    sql.push('{');
                }
                '{' => {
                    let mut placeholder = String::new();
                    loop {
                        match characters.next() {
                            Some('}') => break,
                            Some('{') | None => {
                                return Err(Error::new(
                                    text.span(),
                                    "unmatched `{` in the text; write `{{` for a literal brace",
                                ));
                            }
                            Some(inner) => placeholder.push(inner),
                        }
                    }
                    let name = placeholder_name(&placeholder, text.span())?;
                    sql.push('$');
                    sql.push_str(&name);
                    if !names.contains(&name) {
                        names.push(name);
                    }
                }
                '}' if characters.peek() == Some(&'}') => {
                    characters.next();
                    sql.push('}');
                }
                '}' => {
                    return Err(Error::new(
                        text.span(),
                        "unmatched `}` in the text; write `}}` for a literal brace",
                    ));
                }
                other => sql.push(other),
            }
        }
        Ok(Self { sql, names })
    }
}

/// Checks what stands between `{` and `}` and gives back the name.
fn placeholder_name(placeholder: &str, span: Span) -> Result<String> {
    let argument = placeholder.split(':').next().unwrap_or_default();
    if argument.is_empty() || argument.chars().all(|c| c.is_ascii_digit()) {
        return Err(Error::new(span, "name the placeholder: `{name}`"));
    }
    if let Some((name, _)) = placeholder.split_once(':') {
        return Err(Error::new(
            span,
            format!(
                "placeholder `{{{placeholder}}}` has a format spec; a placeholder is a bound \
                 variable, write `{{{name}}}`"
            ),
        ));
    }
    if placeholder == "_" {
        return Err(Error::new(
            span,
            "placeholder `{_}` can't be `_`: a placeholder captures a variable of its name, and \
             `_` names none; give it a name, such as `{value}`",
        ));
    }
    let mut characters = placeholder.chars();
    let starts_well = characters
        .next()
        .is_some_and(|c| c.is_ascii_alphabetic() || c == '_');
    if !starts_well || !characters.all(|c| c.is_ascii_alphanumeric() || c == '_') {
        return Err(Error::new(
            span,
            format!(
                "placeholder `{{{placeholder}}}` isn't an identifier: a name matches \
                 `[A-Za-z_][A-Za-z0-9_]*`"
            ),
        ));
    }
    if placeholder.starts_with(RESERVED_PREFIX) {
        return Err(Error::new(
            span,
            format!("placeholder `{{{placeholder}}}` uses the reserved prefix `{RESERVED_PREFIX}`"),
        ));
    }
    Ok(placeholder.to_string())
}

/// The local variable a placeholder without an argument captures. A Rust
/// keyword is written as a raw identifier (`r#type`); `self` stays as is.
/// syn doesn't list `gen`, which edition 2024 reserves.
fn captured_variable(name: &str, span: Span) -> Ident {
    let is_plain_identifier = syn::parse_str::<Ident>(name).is_ok() && name != "gen";
    if is_plain_identifier || matches!(name, "self" | "Self" | "super" | "crate") {
        Ident::new(name, span)
    } else {
        Ident::new_raw(name, span)
    }
}

impl RawInput {
    pub(crate) fn expand(&self) -> Result<TokenStream2> {
        let template = Template::parse(&self.text)?;

        let mut given: Vec<(String, &NamedArgument)> = Vec::new();
        for argument in &self.arguments {
            let name = argument.name.unraw().to_string();
            if given.iter().any(|(known, _)| *known == name) {
                return Err(Error::new_spanned(
                    &argument.name,
                    format!("argument `{name}` is given twice"),
                ));
            }
            given.push((name, argument));
        }
        if let Some((name, argument)) = given
            .iter()
            .find(|(name, _)| !template.names.contains(name))
        {
            return Err(Error::new_spanned(
                &argument.name,
                format!("argument `{name}` isn't used in the text"),
            ));
        }

        let bindings = template.names.iter().map(|name| {
            let value = match given.iter().find(|(known, _)| known == name) {
                Some((_, argument)) => {
                    let value = &argument.value;
                    quote!(#value)
                }
                None => {
                    let variable = captured_variable(name, self.text.span());
                    quote!(#variable)
                }
            };
            quote!(.bind(#name, #value))
        });

        let krate = crate::common::crate_path::surrealdb_extra_path();
        let sql = LitStr::new(&template.sql, self.text.span());
        Ok(quote! {
            #krate::query::Raw::new(#sql) #(#bindings)*
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn template(text: &str) -> Result<Template> {
        Template::parse(&LitStr::new(text, Span::call_site()))
    }

    fn error(text: &str) -> String {
        match template(text) {
            Ok(template) => panic!("`{text}` parsed as `{}`", template.sql),
            Err(error) => error.to_string(),
        }
    }

    fn expansion(input: TokenStream2) -> Result<String> {
        Ok(syn::parse2::<RawInput>(input)?.expand()?.to_string())
    }

    #[test]
    fn placeholders_become_parameters_in_order_of_first_use() {
        let parsed = template("count({items}) > {limit} AND {items} != []").unwrap();
        assert_eq!(parsed.sql, "count($items) > $limit AND $items != []");
        assert_eq!(parsed.names, ["items", "limit"]);
    }

    #[test]
    fn doubled_braces_are_literal_braces() {
        let parsed = template("{{ name: {name}, tags: [] }}").unwrap();
        assert_eq!(parsed.sql, "{ name: $name, tags: [] }");
        assert_eq!(parsed.names, ["name"]);

        let parsed = template("{{{x}}}").unwrap();
        assert_eq!(parsed.sql, "{$x}");
        assert_eq!(parsed.names, ["x"]);
    }

    #[test]
    fn text_without_placeholders_is_kept_as_written() {
        let parsed = template("time::now() - $max_age").unwrap();
        assert_eq!(parsed.sql, "time::now() - $max_age");
        assert!(parsed.names.is_empty());
        assert_eq!(template("").unwrap().sql, "");
    }

    #[test]
    fn names_with_digits_underscores_and_keywords_are_placeholders() {
        let parsed = template("{_x1} {A_b} {type}").unwrap();
        assert_eq!(parsed.sql, "$_x1 $A_b $type");
        assert_eq!(parsed.names, ["_x1", "A_b", "type"]);
    }

    #[test]
    fn positional_placeholders_are_errors() {
        assert_eq!(error("a {} b"), "name the placeholder: `{name}`");
        assert_eq!(error("{0}"), "name the placeholder: `{name}`");
    }

    #[test]
    fn a_format_spec_is_an_error() {
        assert!(error("{x:?}").contains("placeholder `{x:?}` has a format spec"));
        assert!(
            error("{x:5}")
                .contains("has a format spec; a placeholder is a bound variable, write `{x}`")
        );
        assert_eq!(error("{:5}"), "name the placeholder: `{name}`");
        assert_eq!(error("{0:?}"), "name the placeholder: `{name}`");
    }

    #[test]
    fn names_that_are_not_identifiers_are_errors() {
        for text in ["{1a}", "{a b}", "{ a }", "{a.b}", "{é}", "{a-b}"] {
            assert!(error(text).contains("isn't an identifier"), "{text}");
        }
    }

    #[test]
    fn an_underscore_name_is_an_error_saying_it_names_no_variable() {
        assert!(error("{_}").contains("placeholder `{_}` can't be `_`"));
        assert!(!error("{_}").contains("isn't an identifier"));
    }

    #[test]
    fn a_reserved_name_is_an_error() {
        assert_eq!(
            error("{qb_x}"),
            "placeholder `{qb_x}` uses the reserved prefix `qb_`"
        );
    }

    #[test]
    fn lone_braces_are_errors() {
        for text in ["{", "a { b", "{a", "{a{b}", "{{{a"] {
            assert!(error(text).starts_with("unmatched `{`"), "{text}");
        }
        for text in ["}", "a } b", "{a}}", "}}}"] {
            assert!(error(text).starts_with("unmatched `}`"), "{text}");
        }
    }

    #[test]
    fn the_expansion_binds_each_distinct_name_once() {
        let expanded = expansion(quote!("{a} + {b} + {a}", b = 2)).unwrap();
        let expected = quote! {
            ::surrealdb_extra::query::Raw::new("$a + $b + $a").bind("a", a).bind("b", 2)
        };
        assert_eq!(expanded, expected.to_string());
    }

    #[test]
    fn a_keyword_placeholder_captures_a_raw_identifier() {
        let expanded = expansion(quote!("{type} {self}")).unwrap();
        let expected = quote! {
            ::surrealdb_extra::query::Raw::new("$type $self").bind("type", r#type).bind("self", self)
        };
        assert_eq!(expanded, expected.to_string());

        let expanded = expansion(quote!("{type}", r#type = 1)).unwrap();
        assert!(expanded.contains(". bind (\"type\" , 1)"), "{expanded}");
    }

    #[test]
    fn the_edition_2024_keyword_gen_captures_a_raw_identifier() {
        let expanded = expansion(quote!("{gen}")).unwrap();
        let expected = quote! {
            ::surrealdb_extra::query::Raw::new("$gen").bind("gen", r#gen)
        };
        assert_eq!(expanded, expected.to_string());
    }

    #[test]
    fn a_trailing_comma_is_accepted() {
        let expanded = expansion(quote!("{a}", a = 1,)).unwrap();
        assert!(expanded.contains(". bind (\"a\" , 1)"), "{expanded}");
        assert!(expansion(quote!("x",)).is_ok());
    }

    #[test]
    fn argument_errors_name_the_argument() {
        let unused = expansion(quote!("{a}", a = 1, b = 2)).unwrap_err();
        assert_eq!(unused.to_string(), "argument `b` isn't used in the text");

        let twice = expansion(quote!("{a}", a = 1, a = 2)).unwrap_err();
        assert_eq!(twice.to_string(), "argument `a` is given twice");

        let positional = expansion(quote!("{a}", 1)).unwrap_err();
        assert_eq!(positional.to_string(), "name the argument: `name = value`");

        let comparison = expansion(quote!("{a}", a == 1)).unwrap_err();
        assert_eq!(comparison.to_string(), "name the argument: `name = value`");
    }

    #[test]
    fn input_that_is_not_a_string_literal_is_an_error() {
        assert!(expansion(quote!(1)).is_err());
        assert!(expansion(quote!()).is_err());
    }
}
