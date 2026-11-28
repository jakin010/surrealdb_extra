use super::{Expr, Field, IntoExpr};
use crate::query::QueryError;
use crate::query::sql_writer::SqlWriter;
use crate::types::Table;

/// One step of a graph path: the edge tables that `outgoing`, `incoming`
/// and `both` follow, and the clauses that filter them.
///
/// A step is a table name (`&str`, `String` or [`Table`]), several tables
/// ([`GraphStep::tables`]) or any table ([`GraphStep::any`], `?`). One table
/// or `?` without clauses renders bare (`->likes`, `->?`); several tables or
/// any clause render in parentheses, so a second table isn't read as
/// another selected field:
///
/// | Step | SurrealQL |
/// |---|---|
/// | `GraphStep::from("likes")` | `->likes` |
/// | `GraphStep::any()` | `->?` |
/// | `GraphStep::tables(["likes", "follows"])` | `->(likes, follows)` |
/// | `GraphStep::any().condition(Expr::field("w").eq(2))` | `->(? WHERE w = $qb_0)` |
/// | `GraphStep::from("likes").limit(5).start(2).alias("liked")` | `->(likes LIMIT 5 START 2 AS liked)` |
///
/// Tables are escaped like table names. The condition binds its values;
/// `LIMIT` and `START` are written as text, always in that order. An empty
/// list of tables makes `build` fail with [`QueryError::EmptyList`] naming
/// `graph step`, an empty table name with [`QueryError::EmptyName`], and an
/// empty alias with [`QueryError::EmptyAlias`].
///
/// ```
/// use surrealdb_extra::query::{Expr, Field, GraphStep, Select};
///
/// let usernames = Field::graph()
///     .outgoing(GraphStep::from("manages").condition(Expr::field("role").eq("owner")))
///     .outgoing("profile")
///     .part("username");
/// let query = Select::fields([usernames]).from("person").build()?;
/// assert_eq!(
///     query.sql(),
///     "SELECT ->(manages WHERE role = $qb_0)->profile.username FROM person"
/// );
/// # Ok::<(), surrealdb_extra::query::QueryError>(())
/// ```
#[derive(Clone, Debug)]
pub struct GraphStep {
    tables: Tables,
    condition: Option<Expr>,
    limit: Option<u64>,
    start: Option<u64>,
    alias: Option<Field>,
}

#[derive(Clone, Debug)]
enum Tables {
    Any,
    List(Vec<Table>),
}

impl GraphStep {
    /// A step through any of the tables: `->(likes, follows)`.
    ///
    /// ```
    /// use surrealdb_extra::query::{Expr, GraphStep};
    ///
    /// let query = Expr::param("user")
    ///     .outgoing(GraphStep::tables(["likes", "follows"]))
    ///     .build()?;
    /// assert_eq!(query.sql(), "$user->(likes, follows)");
    /// # Ok::<(), surrealdb_extra::query::QueryError>(())
    /// ```
    #[must_use]
    pub fn tables<I>(tables: I) -> Self
    where
        I: IntoIterator,
        I::Item: Into<Table>,
    {
        Self::from_tables(Tables::List(tables.into_iter().map(Into::into).collect()))
    }

    /// A step through any table: `->?`.
    ///
    /// ```
    /// use surrealdb_extra::query::{Expr, GraphStep};
    ///
    /// let query = Expr::param("user").outgoing(GraphStep::any()).build()?;
    /// assert_eq!(query.sql(), "$user->?");
    /// # Ok::<(), surrealdb_extra::query::QueryError>(())
    /// ```
    #[must_use]
    pub fn any() -> Self {
        Self::from_tables(Tables::Any)
    }

    /// Keeps only the edges that match: `WHERE condition`. A later call
    /// replaces an earlier one.
    ///
    /// ```
    /// use surrealdb_extra::query::{Expr, GraphStep};
    ///
    /// let query = Expr::param("user")
    ///     .outgoing(GraphStep::from("likes").condition(Expr::field("weight").gt(2)))
    ///     .build()?;
    /// assert_eq!(query.sql(), "$user->(likes WHERE weight > $qb_0)");
    /// # Ok::<(), surrealdb_extra::query::QueryError>(())
    /// ```
    #[must_use]
    pub fn condition(mut self, condition: impl IntoExpr) -> Self {
        self.condition = Some(condition.into_expr());
        self
    }

    /// Keeps at most `limit` edges: `LIMIT limit`. A later call replaces
    /// an earlier one.
    ///
    /// ```
    /// use surrealdb_extra::query::{Expr, GraphStep};
    ///
    /// let query = Expr::param("user")
    ///     .outgoing(GraphStep::from("likes").limit(5))
    ///     .build()?;
    /// assert_eq!(query.sql(), "$user->(likes LIMIT 5)");
    /// # Ok::<(), surrealdb_extra::query::QueryError>(())
    /// ```
    #[must_use]
    pub fn limit(mut self, limit: u64) -> Self {
        self.limit = Some(limit);
        self
    }

    /// Skips the first `start` edges: `START start`, written after any
    /// `LIMIT`. A later call replaces an earlier one.
    ///
    /// ```
    /// use surrealdb_extra::query::{Expr, GraphStep};
    ///
    /// let query = Expr::param("user")
    ///     .outgoing(GraphStep::from("likes").start(2).limit(5))
    ///     .build()?;
    /// assert_eq!(query.sql(), "$user->(likes LIMIT 5 START 2)");
    /// # Ok::<(), surrealdb_extra::query::QueryError>(())
    /// ```
    #[must_use]
    pub fn start(mut self, start: u64) -> Self {
        self.start = Some(start);
        self
    }

    /// Names the step's result: `AS alias`. A later call replaces an
    /// earlier one.
    ///
    /// ```
    /// use surrealdb_extra::query::{Field, GraphStep, Select};
    ///
    /// let liked = Field::graph().outgoing(GraphStep::from("likes").alias("liked"));
    /// let query = Select::fields([liked]).from("person").build()?;
    /// assert_eq!(query.sql(), "SELECT ->(likes AS liked) FROM person");
    /// # Ok::<(), surrealdb_extra::query::QueryError>(())
    /// ```
    #[must_use]
    pub fn alias(mut self, alias: impl Into<Field>) -> Self {
        self.alias = Some(alias.into());
        self
    }

    /// Whether a table name of the step is empty.
    pub(crate) fn has_empty_table(&self) -> bool {
        match &self.tables {
            Tables::Any => false,
            Tables::List(tables) => tables.iter().any(|table| table.as_str().is_empty()),
        }
    }

    /// Writes the step after its arrow, or fails on an empty list of
    /// tables or an empty alias. `clause` names where the path was given.
    pub(crate) fn render(
        &self, writer: &mut SqlWriter, clause: &'static str,
    ) -> Result<(), QueryError> {
        let tables = match &self.tables {
            Tables::List(tables) if tables.is_empty() => {
                return Err(QueryError::EmptyList {
                    clause: "graph step",
                });
            }
            Tables::List(tables) => Some(tables),
            Tables::Any => None,
        };
        let has_clauses = self.condition.is_some()
            || self.limit.is_some()
            || self.start.is_some()
            || self.alias.is_some();
        let parenthesize = has_clauses || tables.is_some_and(|tables| tables.len() > 1);
        if parenthesize {
            writer.push_str("(");
        }
        match tables {
            Some(tables) => {
                for (position, table) in tables.iter().enumerate() {
                    if position > 0 {
                        writer.push_str(", ");
                    }
                    writer.push_name(table.as_str());
                }
            }
            None => writer.push_str("?"),
        }
        if let Some(condition) = &self.condition {
            writer.push_str(" WHERE ");
            condition.render(writer, clause)?;
        }
        if let Some(limit) = self.limit {
            writer.push_str(&format!(" LIMIT {limit}"));
        }
        if let Some(start) = self.start {
            writer.push_str(&format!(" START {start}"));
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
        if parenthesize {
            writer.push_str(")");
        }
        Ok(())
    }

    fn from_tables(tables: Tables) -> Self {
        Self {
            tables,
            condition: None,
            limit: None,
            start: None,
            alias: None,
        }
    }
}

impl From<&str> for GraphStep {
    fn from(table: &str) -> Self {
        Self::from(Table::from(table))
    }
}

impl From<String> for GraphStep {
    fn from(table: String) -> Self {
        Self::from(Table::from(table))
    }
}

impl From<Table> for GraphStep {
    fn from(table: Table) -> Self {
        Self::from_tables(Tables::List(vec![table]))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rendered(step: &GraphStep) -> Result<(String, usize), QueryError> {
        let mut writer = SqlWriter::new();
        step.render(&mut writer, "fields")?;
        let query = writer.finish();
        Ok((query.sql().to_string(), query.variables().len()))
    }

    fn assert_renders(step: &GraphStep, expected: &str) {
        assert_eq!(rendered(step).unwrap().0, expected, "{step:?}");
    }

    #[test]
    fn one_table_or_any_without_clauses_renders_bare() {
        assert_renders(&GraphStep::from("likes"), "likes");
        assert_renders(&GraphStep::from(String::from("likes")), "likes");
        assert_renders(&GraphStep::from(Table::from("likes")), "likes");
        assert_renders(&GraphStep::tables(["likes"]), "likes");
        assert_renders(&GraphStep::any(), "?");
    }

    #[test]
    fn several_tables_without_clauses_render_in_parentheses() {
        assert_renders(&GraphStep::tables(["likes", "follows"]), "(likes, follows)");
        assert_renders(&GraphStep::tables(["a", "b", "c"]), "(a, b, c)");
    }

    #[test]
    fn each_clause_alone_renders_in_parentheses() {
        assert_renders(
            &GraphStep::from("likes").condition(Expr::field("w").eq(1)),
            "(likes WHERE w = $qb_0)",
        );
        assert_renders(&GraphStep::from("likes").limit(5), "(likes LIMIT 5)");
        assert_renders(&GraphStep::from("likes").start(2), "(likes START 2)");
        assert_renders(&GraphStep::from("likes").alias("liked"), "(likes AS liked)");
        assert_renders(
            &GraphStep::any().condition(Expr::field("w").eq(1)),
            "(? WHERE w = $qb_0)",
        );
        assert_renders(&GraphStep::any().alias("x"), "(? AS x)");
    }

    #[test]
    fn every_clause_renders_in_order() {
        assert_renders(
            &GraphStep::tables(["likes", "follows"])
                .alias("liked")
                .start(2)
                .limit(5)
                .condition(Expr::field("w").gt(1)),
            "(likes, follows WHERE w > $qb_0 LIMIT 5 START 2 AS liked)",
        );
    }

    #[test]
    fn limit_and_start_render_limit_first_whatever_the_call_order() {
        assert_renders(
            &GraphStep::from("t").limit(5).start(2),
            "(t LIMIT 5 START 2)",
        );
        assert_renders(
            &GraphStep::from("t").start(2).limit(5),
            "(t LIMIT 5 START 2)",
        );
    }

    #[test]
    fn a_later_call_replaces_an_earlier_one() {
        assert_renders(
            &GraphStep::from("t")
                .condition(Expr::field("a"))
                .condition(Expr::field("b"))
                .limit(1)
                .limit(2)
                .start(3)
                .start(4)
                .alias("x")
                .alias("y"),
            "(t WHERE b LIMIT 2 START 4 AS y)",
        );
    }

    #[test]
    fn tables_and_aliases_are_escaped() {
        assert_renders(&GraphStep::from("user-archive"), "`user-archive`");
        assert_renders(&GraphStep::tables(["select", "a b"]), "(`select`, `a b`)");
        assert_renders(&GraphStep::from("t").alias("value"), "(t AS `value`)");
    }

    #[test]
    fn the_condition_binds_its_values() {
        let (sql, variables) = rendered(
            &GraphStep::from("t").condition(Expr::field("a").eq(1).and(Expr::field("b").eq(2))),
        )
        .unwrap();
        assert_eq!(sql, "(t WHERE a = $qb_0 AND b = $qb_1)");
        assert_eq!(variables, 2);
    }

    #[test]
    fn an_empty_table_list_fails_naming_graph_step() {
        let error = rendered(&GraphStep::tables(Vec::<&str>::new())).unwrap_err();
        assert_eq!(
            error,
            QueryError::EmptyList {
                clause: "graph step"
            }
        );
        let error = rendered(&GraphStep::tables(Vec::<&str>::new()).limit(1)).unwrap_err();
        assert!(matches!(
            error,
            QueryError::EmptyList {
                clause: "graph step"
            }
        ));
    }

    #[test]
    fn an_empty_table_name_is_reported() {
        assert!(GraphStep::from("").has_empty_table());
        assert!(GraphStep::tables(["a", ""]).has_empty_table());
        assert!(!GraphStep::tables(["a", "b"]).has_empty_table());
        assert!(!GraphStep::any().has_empty_table());
        assert!(!GraphStep::tables(Vec::<&str>::new()).has_empty_table());
    }

    #[test]
    fn an_empty_alias_fails_with_empty_alias() {
        let error = rendered(&GraphStep::from("t").alias("")).unwrap_err();
        assert_eq!(error, QueryError::EmptyAlias { clause: "fields" });
    }

    #[test]
    fn an_invalid_condition_fails_naming_the_clause() {
        let error = rendered(&GraphStep::from("t").condition(Expr::field(""))).unwrap_err();
        assert!(
            matches!(
                error,
                QueryError::EmptyName {
                    clause: "fields",
                    ..
                }
            ),
            "{error:?}"
        );
    }

    #[test]
    fn graph_step_is_send_sync_and_clone() {
        fn assert_traits<T: Send + Sync + Clone>() {}
        assert_traits::<GraphStep>();
    }
}
