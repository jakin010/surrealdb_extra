use crate::query::sql_writer::SqlWriter;
use crate::query::{Expr, Field, IntoExpr, QueryError};

/// One item of a `SET` clause: a field, an operator and a value.
///
/// | Assignment | SurrealQL |
/// |---|---|
/// | `Assignment::set("name", "Tobie")` | `name = $qb_0` |
/// | `Assignment::set_add("tags", "new")` | `tags += $qb_0` |
/// | `Assignment::set_subtract("score", 1)` | `score -= $qb_0` |
/// | `Assignment::set_add_unique("seen", "home")` | `seen +?= $qb_0` |
/// | `Assignment::set("nickname", Expr::none())` | `nickname = NONE` |
///
/// The `set*` methods of `CREATE` and `UPDATE` make these. The value is
/// any [`IntoExpr`]: a value is bound, and a value that turns into `NONE`
/// renders `NONE`, which removes the field.
///
/// `Debug` prints each bound value as `<redacted>`.
///
/// ```
/// use surrealdb_extra::query::{Assignment, Expr};
///
/// let name = Assignment::set("name", "Tobie");
/// let older = Assignment::set("age", Expr::field("age") + 1);
/// # let _ = (name, older);
/// ```
#[derive(Clone, Debug)]
pub struct Assignment {
    field: Field,
    operator: Operator,
    value: Expr,
}

#[derive(Clone, Copy, Debug)]
enum Operator {
    Set,
    Add,
    Subtract,
    AddUnique,
}

impl Assignment {
    /// Sets the field to the value: `field = value`.
    pub fn set(field: impl Into<Field>, value: impl IntoExpr) -> Self {
        Self::new(field, Operator::Set, value)
    }

    /// Adds the value to the field, a number or an array: `field += value`.
    pub fn set_add(field: impl Into<Field>, value: impl IntoExpr) -> Self {
        Self::new(field, Operator::Add, value)
    }

    /// Subtracts the value from the field, a number or an array:
    /// `field -= value`.
    pub fn set_subtract(field: impl Into<Field>, value: impl IntoExpr) -> Self {
        Self::new(field, Operator::Subtract, value)
    }

    /// Adds the value to the array field unless it holds it already:
    /// `field +?= value`.
    pub fn set_add_unique(field: impl Into<Field>, value: impl IntoExpr) -> Self {
        Self::new(field, Operator::AddUnique, value)
    }

    /// Writes the item, without `SET`.
    #[cfg_attr(
        not(test),
        expect(dead_code, reason = "the builders of T-11 and T-12 call it")
    )]
    pub(crate) fn render(&self, writer: &mut SqlWriter) -> Result<(), QueryError> {
        const CLAUSE: &str = "set";
        self.field.render(writer, CLAUSE)?;
        writer.push_str(match self.operator {
            Operator::Set => " = ",
            Operator::Add => " += ",
            Operator::Subtract => " -= ",
            Operator::AddUnique => " +?= ",
        });
        self.value.render(writer, CLAUSE)
    }

    fn new(field: impl Into<Field>, operator: Operator, value: impl IntoExpr) -> Self {
        Self {
            field: field.into(),
            operator,
            value: value.into_expr(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::query::Query;
    use crate::types::{SurrealValue, Value};

    fn built(assignment: &Assignment) -> Result<Query, QueryError> {
        let mut writer = SqlWriter::new();
        assignment.render(&mut writer)?;
        Ok(writer.finish())
    }

    fn assert_bound(assignment: &Assignment, expected: &str, value: impl SurrealValue) {
        let query = built(assignment).unwrap();
        assert_eq!(query.sql(), expected);
        assert_eq!(query.variables().len(), 1);
        assert_eq!(query.variables().get("qb_0"), Some(&value.into_value()));
    }

    #[test]
    fn each_operator_renders_its_text() {
        assert_bound(&Assignment::set("name", "Tobie"), "name = $qb_0", "Tobie");
        assert_bound(&Assignment::set_add("tags", "new"), "tags += $qb_0", "new");
        assert_bound(
            &Assignment::set_subtract("score", 1_i64),
            "score -= $qb_0",
            1_i64,
        );
        assert_bound(
            &Assignment::set_add_unique("seen", "home"),
            "seen +?= $qb_0",
            "home",
        );
    }

    #[test]
    fn none_renders_as_a_keyword() {
        for value in [
            Expr::none(),
            Expr::value(None::<String>),
            Expr::value(Value::None),
        ] {
            let query = built(&Assignment::set("nickname", value)).unwrap();
            assert_eq!(query.sql(), "nickname = NONE");
            assert!(query.variables().is_empty());
        }
    }

    #[test]
    fn the_field_is_escaped_and_the_value_may_be_an_expression() {
        let query = built(&Assignment::set("value", Expr::field("age") + 1_i64)).unwrap();
        assert_eq!(query.sql(), "`value` = age + $qb_0");
    }

    #[test]
    fn an_empty_field_fails_naming_the_clause() {
        let error = built(&Assignment::set("", 1_i64)).unwrap_err();
        assert_eq!(error.to_string(), "empty field path in `set`");
    }

    #[test]
    fn assignment_debug_hides_bound_values() {
        let assignment = Assignment::set("password", "secret");
        let printed = format!("{:?}", assignment.clone());
        assert!(printed.contains("<redacted>"), "{printed}");
        assert!(!printed.contains("secret"), "{printed}");
        assert!(printed.contains("password"), "{printed}");
    }
}
