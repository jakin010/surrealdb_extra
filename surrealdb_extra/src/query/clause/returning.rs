use super::Selection;
use crate::query::sql_writer::SqlWriter;
use crate::query::{Expr, IntoExpr, QueryError};

/// The `RETURN` clause of `CREATE`, `UPDATE` and `DELETE`: what the
/// statement gives back.
///
/// | Returning | SurrealQL |
/// |---|---|
/// | `Returning::None` | `RETURN NONE` |
/// | `Returning::Null` | `RETURN NULL` |
/// | `Returning::Diff` | `RETURN DIFF` |
/// | `Returning::After` | `RETURN AFTER` |
/// | `Returning::Before` | `RETURN BEFORE` |
/// | `Returning::value(Expr::field("id"))` | `RETURN VALUE id` |
/// | `Returning::fields(["name", "age"])` | `RETURN name, age` |
///
/// `fields` takes the same [`Selection`] items as a `SELECT` field list.
/// An empty list makes `build` fail with [`QueryError::EmptyList`].
///
/// `Debug` prints each bound value as `<redacted>`.
///
/// ```
/// use surrealdb_extra::query::{Expr, Returning, Selection};
///
/// let after = Returning::After;
/// let id = Returning::value(Expr::field("id"));
/// let some = Returning::fields([Selection::field("name"), Selection::field("n").alias("count")]);
/// # let _ = (after, id, some);
/// ```
#[derive(Clone, Debug)]
pub enum Returning {
    /// Nothing: `RETURN NONE`.
    None,
    /// `NULL` for each record: `RETURN NULL`.
    Null,
    /// The changes as JSON Patch operations: `RETURN DIFF`.
    Diff,
    /// Each record after the change: `RETURN AFTER`.
    After,
    /// Each record before the change: `RETURN BEFORE`.
    Before,
    /// One value for each record: `RETURN VALUE expr`. See
    /// [`Returning::value`].
    Value(Expr),
    /// Some fields of each record: `RETURN a, b AS c`. See
    /// [`Returning::fields`].
    Fields(Vec<Selection>),
}

impl Returning {
    /// One value for each record: `RETURN VALUE expr`.
    pub fn value(expr: impl IntoExpr) -> Self {
        Self::Value(expr.into_expr())
    }

    /// Some fields of each record: `RETURN a, b AS c`.
    pub fn fields<I>(selections: I) -> Self
    where
        I: IntoIterator,
        I::Item: Into<Selection>,
    {
        Self::Fields(selections.into_iter().map(Into::into).collect())
    }

    /// Writes the whole clause, `RETURN ..`.
    pub(crate) fn render(&self, writer: &mut SqlWriter) -> Result<(), QueryError> {
        const CLAUSE: &str = "return";
        writer.push_str("RETURN ");
        match self {
            Self::None => writer.push_str("NONE"),
            Self::Null => writer.push_str("NULL"),
            Self::Diff => writer.push_str("DIFF"),
            Self::After => writer.push_str("AFTER"),
            Self::Before => writer.push_str("BEFORE"),
            Self::Value(expr) => {
                writer.push_str("VALUE ");
                expr.render_whole_value(writer, CLAUSE)?;
            }
            Self::Fields(selections) => Selection::render_all(selections, writer, CLAUSE)?,
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::query::Query;
    use crate::types::SurrealValue;

    fn built(returning: &Returning) -> Result<Query, QueryError> {
        let mut writer = SqlWriter::new();
        returning.render(&mut writer)?;
        Ok(writer.finish())
    }

    fn sql(returning: &Returning) -> String {
        built(returning).unwrap().sql().to_string()
    }

    #[test]
    fn each_keyword_form_renders_its_keyword() {
        assert_eq!(sql(&Returning::None), "RETURN NONE");
        assert_eq!(sql(&Returning::Null), "RETURN NULL");
        assert_eq!(sql(&Returning::Diff), "RETURN DIFF");
        assert_eq!(sql(&Returning::After), "RETURN AFTER");
        assert_eq!(sql(&Returning::Before), "RETURN BEFORE");
    }

    #[test]
    fn value_renders_return_value_and_the_expression() {
        assert_eq!(sql(&Returning::value(Expr::field("id"))), "RETURN VALUE id");
        let query = built(&Returning::value(5_i64)).unwrap();
        assert_eq!(query.sql(), "RETURN VALUE $qb_0");
        assert_eq!(query.variables().get("qb_0"), Some(&5_i64.into_value()));
    }

    #[test]
    fn fields_render_the_selection_list() {
        assert_eq!(
            sql(&Returning::fields([
                Selection::field("a"),
                Selection::field("b").alias("c")
            ])),
            "RETURN a, b AS c"
        );
        assert_eq!(sql(&Returning::fields(["name", "age"])), "RETURN name, age");
    }

    #[test]
    fn an_empty_field_list_fails_naming_the_clause() {
        let error = built(&Returning::fields(Vec::<Selection>::new())).unwrap_err();
        assert_eq!(error, QueryError::EmptyList { clause: "return" });
    }

    #[test]
    fn an_empty_alias_fails_naming_the_clause() {
        let error = built(&Returning::fields([Selection::field("a").alias("")])).unwrap_err();
        assert_eq!(error, QueryError::EmptyAlias { clause: "return" });
    }

    #[test]
    fn an_empty_value_field_fails_naming_the_clause() {
        let error = built(&Returning::value(Expr::field(""))).unwrap_err();
        assert_eq!(error.to_string(), "empty field path in `return`");
    }

    #[test]
    fn returning_debug_hides_bound_values() {
        let returning = Returning::value("secret".to_string());
        let printed = format!("{:?}", returning.clone());
        assert!(printed.contains("<redacted>"), "{printed}");
        assert!(!printed.contains("secret"), "{printed}");
    }
}
