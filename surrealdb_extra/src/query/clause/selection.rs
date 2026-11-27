use crate::query::sql_writer::SqlWriter;
use crate::query::{Expr, Field, IntoExpr, QueryError};

/// One item of a `SELECT` field list or a `RETURN` list: a field, an
/// expression or `*`, with an optional alias.
///
/// | Selection | SurrealQL |
/// |---|---|
/// | `Selection::field("name")`, `"name".into()` | `name` |
/// | `Selection::field("name").alias("full_name")` | `name AS full_name` |
/// | `Selection::expr(Expr::function("math::sum", [Expr::field("orders.total")])).alias("spent")` | `math::sum(orders.total) AS spent` |
/// | `Selection::all()` | `*` |
///
/// The alias is a field path: it is split on `.` and each part escaped, so
/// `.alias("a.b")` renders `AS a.b`, which builds a nested object. An empty
/// alias makes `build` fail with [`QueryError::EmptyAlias`]. SurrealDB
/// rejects an alias on `*`.
///
/// `Debug` prints each bound value as `<redacted>`.
///
/// ```
/// use surrealdb_extra::query::{Expr, Selection};
///
/// let name = Selection::field("name").alias("full_name");
/// let spent = Selection::expr(Expr::function("math::sum", [Expr::field("orders.total")]))
///     .alias("spent");
/// let everything = Selection::all();
/// let short: Selection = "age".into();
/// # let _ = (name, spent, everything, short);
/// ```
#[derive(Clone, Debug)]
pub struct Selection {
    item: Item,
    alias: Option<Field>,
}

#[derive(Clone, Debug)]
enum Item {
    Field(Field),
    Expr(Expr),
    All,
}

impl Selection {
    /// A field path: `name`.
    pub fn field(field: impl Into<Field>) -> Self {
        Self::from_item(Item::Field(field.into()))
    }

    /// An expression, such as a function call or a subquery.
    pub fn expr(expr: impl IntoExpr) -> Self {
        Self::from_item(Item::Expr(expr.into_expr()))
    }

    /// Every field of the record, `*`, next to other items.
    pub fn all() -> Self {
        Self::from_item(Item::All)
    }

    /// Names the item in the result: `AS alias`. A later call replaces an
    /// earlier one.
    #[must_use]
    pub fn alias(mut self, alias: impl Into<Field>) -> Self {
        self.alias = Some(alias.into());
        self
    }

    /// Writes the items joined with `, `, or fails on an empty list,
    /// naming `clause`.
    #[cfg_attr(
        not(test),
        expect(
            dead_code,
            reason = "`Return` and the builders of T-10 to T-13 call it"
        )
    )]
    pub(crate) fn render_all(
        selections: &[Self], writer: &mut SqlWriter, clause: &'static str,
    ) -> Result<(), QueryError> {
        if selections.is_empty() {
            return Err(QueryError::EmptyList { clause });
        }
        for (position, selection) in selections.iter().enumerate() {
            if position > 0 {
                writer.push_str(", ");
            }
            selection.render(writer, clause)?;
        }
        Ok(())
    }

    fn render(&self, writer: &mut SqlWriter, clause: &'static str) -> Result<(), QueryError> {
        match &self.item {
            Item::Field(field) => field.render(writer, clause)?,
            Item::Expr(expr) => expr.render(writer, clause)?,
            Item::All => writer.push_str("*"),
        }
        if let Some(alias) = &self.alias {
            writer.push_str(" AS ");
            alias.render(writer, clause).map_err(|error| match error {
                QueryError::EmptyName {
                    kind: "field path",
                    input,
                    ..
                } if input.is_empty() => QueryError::EmptyAlias { clause },
                error => error,
            })?;
        }
        Ok(())
    }

    fn from_item(item: Item) -> Self {
        Self { item, alias: None }
    }
}

impl From<&str> for Selection {
    fn from(field: &str) -> Self {
        Self::field(field)
    }
}

impl From<String> for Selection {
    fn from(field: String) -> Self {
        Self::field(field)
    }
}

impl From<Field> for Selection {
    fn from(field: Field) -> Self {
        Self::field(field)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::query::Query;
    use crate::types::SurrealValue;

    fn built(selections: &[Selection]) -> Result<Query, QueryError> {
        let mut writer = SqlWriter::new();
        Selection::render_all(selections, &mut writer, "fields")?;
        Ok(writer.finish())
    }

    fn sql(selection: Selection) -> String {
        built(&[selection]).unwrap().sql().to_string()
    }

    #[test]
    fn a_field_renders_as_its_path() {
        assert_eq!(sql(Selection::field("address.city")), "address.city");
        assert_eq!(sql(Selection::field("value")), "`value`");
        assert_eq!(sql(Selection::field(Field::new("tags").all())), "tags.*");
    }

    #[test]
    fn a_str_string_or_field_is_a_field_selection() {
        assert_eq!(sql("name".into()), "name");
        assert_eq!(sql(String::from("a.b").into()), "a.b");
        assert_eq!(sql(Field::new("x").into()), "x");
    }

    #[test]
    fn an_expression_renders_as_written() {
        let sum = Selection::expr(Expr::function("math::sum", [Expr::field("orders.total")]))
            .alias("spent");
        assert_eq!(sql(sum), "math::sum(orders.total) AS spent");
    }

    #[test]
    fn an_expression_value_is_bound() {
        let query = built(&[Selection::expr(5_i64).alias("five")]).unwrap();
        assert_eq!(query.sql(), "$qb_0 AS five");
        assert_eq!(query.variables().get("qb_0"), Some(&5_i64.into_value()));
    }

    #[test]
    fn all_renders_a_star_next_to_other_items() {
        assert_eq!(sql(Selection::all()), "*");
        let query = built(&[Selection::all(), Selection::field("name").alias("x")]).unwrap();
        assert_eq!(query.sql(), "*, name AS x");
    }

    #[test]
    fn an_alias_renders_after_as() {
        assert_eq!(
            sql(Selection::field("name").alias("full_name")),
            "name AS full_name"
        );
    }

    #[test]
    fn a_dotted_alias_is_a_nested_path() {
        assert_eq!(sql(Selection::field("x").alias("a.b")), "x AS a.b");
    }

    #[test]
    fn a_keyword_or_odd_alias_is_escaped_per_part() {
        assert_eq!(sql(Selection::field("x").alias("select")), "x AS `select`");
        assert_eq!(
            sql(Selection::field("x").alias("value.full name")),
            "x AS `value`.`full name`"
        );
    }

    #[test]
    fn a_later_alias_replaces_an_earlier_one() {
        assert_eq!(sql(Selection::field("x").alias("a").alias("b")), "x AS b");
    }

    #[test]
    fn items_join_with_commas() {
        let query = built(&["a".into(), Selection::field("b").alias("c")]).unwrap();
        assert_eq!(query.sql(), "a, b AS c");
    }

    #[test]
    fn an_empty_alias_fails_naming_it() {
        let error = built(&[Selection::field("a").alias("")]).unwrap_err();
        assert_eq!(error, QueryError::EmptyAlias { clause: "fields" });
        assert_eq!(error.to_string(), "empty alias in `fields`");
    }

    #[test]
    fn an_alias_with_an_empty_part_fails_naming_the_path() {
        let error = built(&[Selection::field("a").alias("b..c")]).unwrap_err();
        assert_eq!(
            error.to_string(),
            "empty part in field path `b..c` in `fields`"
        );
    }

    #[test]
    fn an_empty_field_fails_naming_the_clause() {
        let error = built(&[Selection::field("")]).unwrap_err();
        assert_eq!(error.to_string(), "empty field path in `fields`");
    }

    #[test]
    fn an_empty_list_fails_naming_the_clause() {
        let error = built(&[]).unwrap_err();
        assert_eq!(error, QueryError::EmptyList { clause: "fields" });
    }

    #[test]
    fn selection_debug_hides_bound_values() {
        let selection = Selection::expr("secret".to_string()).alias("x");
        let printed = format!("{:?}", selection.clone());
        assert!(printed.contains("<redacted>"), "{printed}");
        assert!(!printed.contains("secret"), "{printed}");
    }
}
