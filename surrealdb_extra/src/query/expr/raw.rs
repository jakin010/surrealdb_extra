use std::fmt;

use super::{Expr, IntoExpr};
use crate::query::redacted::RedactedMap;
use crate::query::sql_writer::SqlWriter;
use crate::query::statement::sealed::Sealed;
use crate::query::{BuildOptions, Query, QueryError, Statement};
use crate::types::{SurrealValue, Value};

/// A SurrealQL fragment written by hand, with its own bound variables.
///
/// The text is kept exactly as written and is never scanned or checked:
/// a bound name the text doesn't use is still bound, and SurrealDB's own
/// parameters, such as `$this` or `$parent`, aren't looked at. A `Raw` goes
/// anywhere an expression goes ([`IntoExpr`]) and is a [`Statement`] too.
///
/// A bind name must match `[A-Za-z_][A-Za-z0-9_]*` and must not start with
/// the reserved prefix `qb_`, which the generated variables use, nor with
/// the [`BuildOptions::prefix`] of the build. One name
/// bound twice, on one `Raw` or on two fragments of one query, is bound
/// once when the values are the same, number type included: `1` and `1.0`
/// are two different values. `bind` itself never fails: an invalid
/// name, a reserved one or two different values for one name make `build`
/// fail with a [`QueryError`] naming the variable.
///
/// As the operand of an operator, of `!` or of a path, the fragment is
/// wrapped in parentheses, so `a OR b` stays one operand. On its own, as a
/// statement and as a function argument it renders bare.
///
/// `Debug` prints the text and the bind names, with each value as
/// `<redacted>`.
///
/// ```
/// use surrealdb_extra::query::{Expr, Raw};
/// use surrealdb_extra::types::Duration;
///
/// let max_age = Raw::new("time::now() - $max_age").bind("max_age", Duration::from_secs(60));
/// let fresh = Expr::field("updated_at").gt(max_age);
/// # let _ = fresh;
/// ```
#[derive(Clone)]
pub struct Raw {
    text: String,
    bindings: Vec<(String, Value)>,
}

impl Raw {
    /// A fragment rendered as `text`, unchanged.
    pub fn new(text: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            bindings: Vec::new(),
        }
    }

    /// Binds `value` to the variable `name`, which the text refers to as
    /// `$name`.
    #[must_use]
    pub fn bind(mut self, name: impl Into<String>, value: impl SurrealValue) -> Self {
        self.bindings.push((name.into(), value.into_value()));
        self
    }

    /// The fragment on its own: its text and its bindings.
    ///
    /// # Errors
    ///
    /// Fails with [`QueryError::InvalidBindName`] or
    /// [`QueryError::ReservedPrefix`] for a bind name, or
    /// [`QueryError::ConflictingBinding`] for one name bound to two
    /// different values.
    pub fn build(self) -> Result<Query, QueryError> {
        self.build_with(BuildOptions::new())
    }

    /// [`build`](Self::build) with [`BuildOptions`]. The bindings stay
    /// variables under
    /// [`inline_trusted_values`](BuildOptions::inline_trusted_values), and
    /// a bind name that starts with the options' prefix is reserved.
    ///
    /// # Errors
    ///
    /// Fails as [`build`](Self::build) does, and with
    /// [`QueryError::InvalidPrefix`] for an invalid prefix.
    pub fn build_with(self, options: BuildOptions) -> Result<Query, QueryError> {
        let mut writer = SqlWriter::from_options(options)?;
        self.render(&mut writer)?;
        Ok(writer.finish())
    }

    /// Binds the variables, then writes the text. Fails on an invalid or
    /// reserved bind name, or a name already bound to a different value.
    pub(crate) fn render(&self, writer: &mut SqlWriter) -> Result<(), QueryError> {
        for (name, value) in &self.bindings {
            writer.bind(name, value.clone())?;
        }
        writer.push_str(&self.text);
        Ok(())
    }
}

impl IntoExpr for Raw {
    fn into_expr(self) -> Expr {
        Expr::from(self)
    }
}

impl Sealed for Raw {
    #[expect(
        private_interfaces,
        reason = "only this crate implements or calls it; outside the crate the trait can't be named"
    )]
    fn render(&self, writer: &mut SqlWriter) -> Result<(), QueryError> {
        Self::render(self, writer)
    }
}

impl Statement for Raw {}

impl fmt::Debug for Raw {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("Raw")
            .field("text", &self.text)
            .field(
                "bindings",
                &RedactedMap(self.bindings.iter().map(|(name, _)| name)),
            )
            .finish()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::query::Query;
    use crate::types::{Duration, Variables};

    fn built(raw: &Raw) -> Result<Query, QueryError> {
        let mut writer = SqlWriter::new();
        raw.render(&mut writer)?;
        Ok(writer.finish())
    }

    fn built_as_statement(statement: &impl Statement) -> Result<Query, QueryError> {
        let mut writer = SqlWriter::new();
        Sealed::render(statement, &mut writer)?;
        Ok(writer.finish())
    }

    fn variables(values: Vec<(&str, Value)>) -> Variables {
        let mut variables = Variables::new();
        for (name, value) in values {
            variables.insert(name, value);
        }
        variables
    }

    #[test]
    fn the_text_renders_unchanged_with_its_variable_bound() {
        let raw = Raw::new("time::now() - $max_age").bind("max_age", Duration::from_secs(60));
        let query = built(&raw).unwrap();
        assert_eq!(query.sql(), "time::now() - $max_age");
        assert_eq!(
            query.variables(),
            &variables(vec![("max_age", Duration::from_secs(60).into_value())])
        );
    }

    #[test]
    fn text_without_bindings_renders_unchanged_and_binds_nothing() {
        let query = built(&Raw::new("  a OR  b ; -- $x `odd` ")).unwrap();
        assert_eq!(query.sql(), "  a OR  b ; -- $x `odd` ");
        assert!(query.variables().is_empty());
    }

    #[test]
    fn a_bound_name_the_text_does_not_use_is_still_bound() {
        let query = built(&Raw::new("$this.age > 3").bind("unused", 1_i64)).unwrap();
        assert_eq!(query.sql(), "$this.age > 3");
        assert_eq!(
            query.variables(),
            &variables(vec![("unused", 1_i64.into_value())])
        );
    }

    #[test]
    fn several_names_are_all_bound() {
        let raw = Raw::new("$a + $b").bind("a", 1_i64).bind("b", 2_i64);
        assert_eq!(
            built(&raw).unwrap().variables(),
            &variables(vec![("a", 1_i64.into_value()), ("b", 2_i64.into_value())])
        );
    }

    #[test]
    fn one_name_bound_twice_to_the_same_value_is_bound_once() {
        let raw = Raw::new("$a").bind("a", 1_i64).bind("a", 1_i64);
        assert_eq!(
            built(&raw).unwrap().variables(),
            &variables(vec![("a", 1_i64.into_value())])
        );
    }

    #[test]
    fn one_name_bound_twice_to_different_values_fails_naming_it() {
        let raw = Raw::new("$a").bind("a", 1_i64).bind("a", 2_i64);
        let error = built(&raw).unwrap_err();
        assert!(matches!(&error, QueryError::ConflictingBinding { name } if name == "a"));
        assert!(error.to_string().contains("`a`"), "{error}");
    }

    #[test]
    fn an_int_and_a_float_under_one_name_in_two_fragments_conflict() {
        let expr = Expr::field("a")
            .gt(Raw::new("$x / 2").bind("x", 1_i64))
            .and(Expr::field("b").eq(Raw::new("$x / 2").bind("x", 1.0_f64)));
        let mut writer = SqlWriter::new();
        assert!(matches!(
            expr.render(&mut writer, "where"),
            Err(QueryError::ConflictingBinding { name }) if name == "x"
        ));
    }

    #[test]
    fn a_reserved_bind_name_fails_naming_it() {
        for name in ["qb_x", "qb_0", "qb_"] {
            let error = built(&Raw::new("1").bind(name, 1_i64)).unwrap_err();
            assert!(
                matches!(&error, QueryError::ReservedPrefix { name: reported, prefix } if reported == name && prefix == "qb_"),
                "{name}: {error:?}"
            );
            assert_eq!(
                error.to_string(),
                format!("variable `{name}` uses the reserved prefix `qb_`")
            );
        }
    }

    #[test]
    fn a_bind_name_that_is_no_identifier_fails_naming_it() {
        for name in ["", "a b", "1a", "a-b", "$a"] {
            let error = built(&Raw::new("1").bind(name, 1_i64)).unwrap_err();
            assert!(
                matches!(&error, QueryError::InvalidBindName { name: reported } if reported == name),
                "{name:?}: {error:?}"
            );
            assert!(error.to_string().contains(&format!("`{name}`")), "{error}");
        }
    }

    #[test]
    fn bind_names_are_case_sensitive_about_the_reserved_prefix() {
        let query = built(&Raw::new("$QB_x").bind("QB_x", 1_i64)).unwrap();
        assert_eq!(
            query.variables(),
            &variables(vec![("QB_x", 1_i64.into_value())])
        );
    }

    #[test]
    fn a_raw_statement_renders_its_text_without_a_semicolon() {
        let raw = Raw::new("RETURN $x").bind("x", 1_i64);
        let query = built_as_statement(&raw).unwrap();
        assert_eq!(query.sql(), "RETURN $x");
        assert_eq!(
            query.variables(),
            &variables(vec![("x", 1_i64.into_value())])
        );
    }

    #[test]
    fn a_raw_statement_with_a_reserved_name_fails() {
        let error = built_as_statement(&Raw::new("1").bind("qb_x", 1_i64)).unwrap_err();
        assert!(matches!(error, QueryError::ReservedPrefix { .. }));
    }

    #[test]
    fn debug_shows_the_text_and_names_but_not_the_values() {
        let raw = Raw::new("crypto::argon2::compare(password, $password)")
            .bind("password", "hunter2-secret".to_string());
        let debug = format!("{raw:?}");
        assert!(!debug.contains("hunter2-secret"), "{debug}");
        assert_eq!(
            debug,
            r#"Raw { text: "crypto::argon2::compare(password, $password)", bindings: {"password": <redacted>} }"#
        );
    }

    #[test]
    fn debug_of_an_expression_holding_a_raw_hides_its_values() {
        let expr = Expr::field("a").eq(Raw::new("$s").bind("s", "hunter2-secret".to_string()));
        let debug = format!("{expr:?}");
        assert!(!debug.contains("hunter2-secret"), "{debug}");
        assert!(debug.contains("<redacted>"), "{debug}");
    }

    #[test]
    fn raw_is_send_sync_and_clone() {
        fn assert_traits<T: Send + Sync + Clone>() {}
        assert_traits::<Raw>();
    }
}
