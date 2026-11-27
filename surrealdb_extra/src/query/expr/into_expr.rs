use super::{Expr, Field};
use crate::types::SurrealValue;

/// Turns something into an [`Expr`]: an expression as is, a [`Field`] as a
/// field path, and any [`SurrealValue`] as a bound value.
///
/// A string is a value here, not a field: `"vip"` passed as `impl IntoExpr`
/// binds the string `vip`. Use [`Expr::field`] or [`Field`] for a field.
pub trait IntoExpr {
    /// Converts `self` into an expression.
    fn into_expr(self) -> Expr;
}

impl IntoExpr for Expr {
    fn into_expr(self) -> Expr {
        self
    }
}

impl IntoExpr for Field {
    fn into_expr(self) -> Expr {
        Expr::from(self)
    }
}

impl<T: SurrealValue> IntoExpr for T {
    fn into_expr(self) -> Expr {
        Expr::value(self)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::query::sql_writer::SqlWriter;
    use crate::types::Value;

    fn rendered(expr: impl IntoExpr) -> (String, Option<Value>) {
        let mut writer = SqlWriter::new();
        expr.into_expr().render(&mut writer, "where").unwrap();
        let query = writer.finish();
        (
            query.sql().to_string(),
            query.variables().get("qb_0").cloned(),
        )
    }

    #[test]
    fn an_expr_stays_as_it_is() {
        assert_eq!(rendered(Expr::param("x")), ("$x".to_string(), None));
    }

    #[test]
    fn a_field_becomes_a_field_path() {
        assert_eq!(rendered(Field::new("a.b")), ("a.b".to_string(), None));
    }

    #[test]
    fn a_string_is_bound_as_a_value_not_a_field() {
        assert_eq!(
            rendered("vip"),
            ("$qb_0".to_string(), Some("vip".to_string().into_value()))
        );
        assert_eq!(
            rendered(String::from("vip")),
            ("$qb_0".to_string(), Some("vip".to_string().into_value()))
        );
    }

    #[test]
    fn any_surreal_value_is_bound() {
        assert_eq!(
            rendered(18_i64),
            ("$qb_0".to_string(), Some(18_i64.into_value()))
        );
        assert_eq!(rendered(None::<i64>), ("NONE".to_string(), None));
        assert_eq!(rendered(Value::Null), ("NULL".to_string(), None));
    }
}
