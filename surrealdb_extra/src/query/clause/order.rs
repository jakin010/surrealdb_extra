use crate::query::sql_writer::SqlWriter;
use crate::query::{Expr, Field, IntoExpr, QueryError};

/// One item of `ORDER BY`: a field or a function call, with its options.
///
/// | Order | SurrealQL |
/// |---|---|
/// | `Order::by("spent").numeric().desc()` | `spent NUMERIC DESC` |
/// | `Order::by("full_name").collate().asc()` | `full_name COLLATE ASC` |
/// | `Order::function("string::lowercase", [Expr::field("name")])` | `string::lowercase(name)` |
///
/// The options render in the order `COLLATE`, `NUMERIC`, then `ASC` or
/// `DESC`, whatever the call order. A function name follows the rule of
/// [`Expr::function`]: any other name makes `build` fail with
/// [`QueryError::InvalidFunctionName`]. A random order, `ORDER BY RAND()`,
/// is a method of the `SELECT` builder.
///
/// `Debug` prints each bound value as `<redacted>`.
///
/// ```
/// use surrealdb_extra::query::{Expr, Order};
///
/// let spent = Order::by("spent").numeric().desc();
/// let name = Order::function("string::lowercase", [Expr::field("name")]).asc();
/// # let _ = (spent, name);
/// ```
#[derive(Clone, Debug)]
pub struct Order {
    key: Expr,
    collate: bool,
    numeric: bool,
    direction: Option<Direction>,
}

#[derive(Clone, Copy, Debug)]
enum Direction {
    Asc,
    Desc,
}

impl Order {
    /// Orders by a field.
    pub fn by(field: impl Into<Field>) -> Self {
        Self::from_key(Expr::field(field))
    }

    /// Orders by a function call: `name(arg, arg)`.
    pub fn function<I>(name: impl Into<String>, args: I) -> Self
    where
        I: IntoIterator,
        I::Item: IntoExpr,
    {
        Self::from_key(Expr::function(name, args))
    }

    /// Compares text in Unicode collation order: `COLLATE`.
    #[must_use]
    pub fn collate(mut self) -> Self {
        self.collate = true;
        self
    }

    /// Compares the numbers inside text as numbers: `NUMERIC`.
    #[must_use]
    pub fn numeric(mut self) -> Self {
        self.numeric = true;
        self
    }

    /// Ascending: `ASC`. Replaces an earlier [`desc`](Self::desc).
    #[must_use]
    pub fn asc(mut self) -> Self {
        self.direction = Some(Direction::Asc);
        self
    }

    /// Descending: `DESC`. Replaces an earlier [`asc`](Self::asc).
    #[must_use]
    pub fn desc(mut self) -> Self {
        self.direction = Some(Direction::Desc);
        self
    }

    /// Writes the item, without `ORDER BY`.
    #[cfg_attr(
        not(test),
        expect(dead_code, reason = "the SELECT builder of T-10 calls it")
    )]
    pub(crate) fn render(&self, writer: &mut SqlWriter) -> Result<(), QueryError> {
        self.key.render(writer, "order by")?;
        if self.collate {
            writer.push_str(" COLLATE");
        }
        if self.numeric {
            writer.push_str(" NUMERIC");
        }
        match self.direction {
            Some(Direction::Asc) => writer.push_str(" ASC"),
            Some(Direction::Desc) => writer.push_str(" DESC"),
            None => {}
        }
        Ok(())
    }

    fn from_key(key: Expr) -> Self {
        Self {
            key,
            collate: false,
            numeric: false,
            direction: None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::query::Query;

    fn built(order: &Order) -> Result<Query, QueryError> {
        let mut writer = SqlWriter::new();
        order.render(&mut writer)?;
        Ok(writer.finish())
    }

    fn sql(order: &Order) -> String {
        built(order).unwrap().sql().to_string()
    }

    #[test]
    fn a_field_renders_alone_without_options() {
        assert_eq!(sql(&Order::by("spent")), "spent");
        assert_eq!(sql(&Order::by("value")), "`value`");
    }

    #[test]
    fn each_option_renders_its_keyword() {
        assert_eq!(sql(&Order::by("a").collate()), "a COLLATE");
        assert_eq!(sql(&Order::by("a").numeric()), "a NUMERIC");
        assert_eq!(sql(&Order::by("a").asc()), "a ASC");
        assert_eq!(sql(&Order::by("a").desc()), "a DESC");
    }

    #[test]
    fn options_render_in_grammar_order_whatever_the_call_order() {
        assert_eq!(
            sql(&Order::by("spent").numeric().desc()),
            "spent NUMERIC DESC"
        );
        assert_eq!(
            sql(&Order::by("full_name").collate().asc()),
            "full_name COLLATE ASC"
        );
        assert_eq!(
            sql(&Order::by("a").desc().numeric().collate()),
            "a COLLATE NUMERIC DESC"
        );
    }

    #[test]
    fn a_later_direction_replaces_an_earlier_one() {
        assert_eq!(sql(&Order::by("a").asc().desc()), "a DESC");
        assert_eq!(sql(&Order::by("a").desc().asc()), "a ASC");
    }

    #[test]
    fn a_function_renders_as_a_call() {
        let lowered = Order::function("string::lowercase", [Expr::field("name")]);
        assert_eq!(sql(&lowered), "string::lowercase(name)");
        assert_eq!(
            sql(&lowered.collate().desc()),
            "string::lowercase(name) COLLATE DESC"
        );
    }

    #[test]
    fn a_function_argument_value_is_bound() {
        let query = built(&Order::function("math::abs", [5_i64])).unwrap();
        assert_eq!(query.sql(), "math::abs($qb_0)");
        assert_eq!(query.variables().len(), 1);
    }

    #[test]
    fn a_bad_function_name_fails_naming_it() {
        let error = built(&Order::function("string::", [Expr::field("name")])).unwrap_err();
        assert_eq!(
            error,
            QueryError::InvalidFunctionName {
                name: "string::".to_string()
            }
        );
    }

    #[test]
    fn an_empty_field_fails_naming_the_clause() {
        let error = built(&Order::by("")).unwrap_err();
        assert_eq!(error.to_string(), "empty field path in `order by`");
    }

    #[test]
    fn order_debug_hides_bound_values() {
        let order = Order::function("f", ["secret".to_string()]).desc();
        let printed = format!("{:?}", order.clone());
        assert!(printed.contains("<redacted>"), "{printed}");
        assert!(!printed.contains("secret"), "{printed}");
    }
}
