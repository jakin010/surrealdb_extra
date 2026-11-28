use std::fmt;
use std::marker::PhantomData;

use crate::query::sql_writer::SqlWriter;
use crate::query::statement::Sealed;
use crate::query::{
    BuildOptions, DataState, Expr, IntoExpr, NoData, Query, QueryError, Statement, Target,
};
use crate::types::{RecordId, Table};

/// A `RELATE` statement: `RELATE from->edge->to`.
///
/// A builder nests in an expression or as a target, in parentheses, its
/// values numbered on from the outer query's. `Debug` prints each bound
/// value as `<redacted>`.
pub struct Relate<D: DataState = NoData> {
    from: Expr,
    edge: Edge,
    to: Expr,
    state: PhantomData<fn() -> D>,
}

/// The edge of a [`Relate`]: a table name, a record id or an expression.
///
/// A table name (`&str`, `String` or [`Table`]) is escaped like one, a
/// [`RecordId`] is bound, and an [`Expr`] renders bare when it is a
/// parameter and in parentheses otherwise.
///
/// ```
/// use surrealdb_extra::query::{Edge, Expr};
/// use surrealdb_extra::types::RecordId;
///
/// let table = Edge::from("likes");
/// let record = Edge::from(RecordId::new("likes", 5));
/// let param = Edge::from(Expr::param("edge"));
/// # let _ = (table, record, param);
/// ```
#[derive(Clone, Debug)]
pub struct Edge {
    kind: EdgeKind,
}

#[derive(Clone, Debug)]
enum EdgeKind {
    Table(Target),
    Expr(Expr),
}

impl Relate<NoData> {
    /// Relates `from` to `to` through `edge`.
    #[must_use]
    pub fn new(from: impl IntoExpr, edge: impl Into<Edge>, to: impl IntoExpr) -> Self {
        Self {
            from: from.into_expr(),
            edge: edge.into(),
            to: to.into_expr(),
            state: PhantomData,
        }
    }
}

impl<D: DataState> Relate<D> {
    /// The SurrealQL text and its variables, or the first input that is
    /// wrong.
    ///
    /// # Errors
    ///
    /// Fails with the [`QueryError`] of the first input that is wrong.
    pub fn build(self) -> Result<Query, QueryError> {
        self.build_with(BuildOptions::new())
    }

    /// [`build`](Self::build) with [`BuildOptions`]: a prefix for the
    /// generated variables, or values written into the text.
    ///
    /// # Errors
    ///
    /// Fails as [`build`](Self::build) does, and with
    /// [`QueryError::InvalidPrefix`] for an invalid prefix.
    pub fn build_with(self, options: BuildOptions) -> Result<Query, QueryError> {
        let mut writer = SqlWriter::from_options(options)?;
        Sealed::render(&self, &mut writer)?;
        Ok(writer.finish())
    }

    /// Builds, then gives the SDK query for `db` with the SQL set and the
    /// variables bound (see [`Query::db`]).
    ///
    /// # Errors
    ///
    /// Fails with the [`QueryError`] that [`build`](Self::build) returns.
    #[cfg(feature = "surrealdb")]
    pub fn db<C: surrealdb::Connection>(
        self, db: &surrealdb::Surreal<C>,
    ) -> Result<surrealdb::method::Query<'_, C>, QueryError> {
        Ok(self.build()?.db(db))
    }

    /// Builds, then gives the SDK query for the SDK transaction `transaction`
    /// with the SQL set and the variables bound (see
    /// [`Query::db_transaction`]).
    ///
    /// # Errors
    ///
    /// Fails with the [`QueryError`] that [`build`](Self::build) returns.
    #[cfg(feature = "surrealdb")]
    pub fn db_transaction<C: surrealdb::Connection>(
        self, transaction: &surrealdb::method::Transaction<C>,
    ) -> Result<surrealdb::method::Query<'_, C>, QueryError> {
        Ok(self.build()?.db_transaction(transaction))
    }
}

impl Edge {
    fn render(&self, writer: &mut SqlWriter) -> Result<(), QueryError> {
        match &self.kind {
            EdgeKind::Table(table) => table.render(writer, "relate"),
            EdgeKind::Expr(expr) => expr.render_in_relate(writer, "relate"),
        }
    }
}

impl From<&str> for Edge {
    fn from(table: &str) -> Self {
        Self::from(Table::from(table))
    }
}

impl From<String> for Edge {
    fn from(table: String) -> Self {
        Self::from(Table::from(table))
    }
}

impl From<Table> for Edge {
    fn from(table: Table) -> Self {
        Self {
            kind: EdgeKind::Table(Target::from(table)),
        }
    }
}

impl From<RecordId> for Edge {
    fn from(record: RecordId) -> Self {
        Self::from(Expr::value(record))
    }
}

impl From<Expr> for Edge {
    fn from(expr: Expr) -> Self {
        Self {
            kind: EdgeKind::Expr(expr),
        }
    }
}

impl<D: DataState> Clone for Relate<D> {
    fn clone(&self) -> Self {
        Self {
            from: self.from.clone(),
            edge: self.edge.clone(),
            to: self.to.clone(),
            state: PhantomData,
        }
    }
}

impl<D: DataState> fmt::Debug for Relate<D> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("Relate")
            .field("from", &self.from)
            .field("edge", &self.edge)
            .field("to", &self.to)
            .finish()
    }
}

impl<D: DataState> Sealed for Relate<D> {
    #[expect(
        private_interfaces,
        reason = "only this crate implements or calls it; outside the crate the trait can't be named"
    )]
    fn render(&self, writer: &mut SqlWriter) -> Result<(), QueryError> {
        writer.push_str("RELATE ");
        self.from.render_in_relate(writer, "relate")?;
        writer.push_str("->");
        self.edge.render(writer)?;
        writer.push_str("->");
        self.to.render_in_relate(writer, "relate")
    }
}

impl<D: DataState> Statement for Relate<D> {}

impl<D: DataState + 'static> IntoExpr for Relate<D> {
    fn into_expr(self) -> Expr {
        Expr::from_statement(self)
    }
}

impl<D: DataState + 'static> From<Relate<D>> for Target {
    fn from(relate: Relate<D>) -> Self {
        Self::from(Expr::from_statement(relate))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::query::{Batch, Block, Select, TopLevelStatement};

    fn person() -> RecordId {
        RecordId::new("person", "tobie")
    }

    #[test]
    fn a_relate_renders_its_ends_and_edge() {
        let query = Relate::new(person(), "likes", Expr::param("post"))
            .build()
            .unwrap();
        assert_eq!(query.sql(), "RELATE $qb_0->likes->$post");
    }

    #[test]
    fn a_path_end_renders_in_parentheses() {
        let query = Relate::new(
            Expr::param("user").part("id"),
            RecordId::new("likes", 5),
            Select::value(Expr::field("id")).from("article"),
        )
        .build()
        .unwrap();
        assert_eq!(
            query.sql(),
            "RELATE ($user.id)->$qb_0->(SELECT VALUE id FROM article)"
        );
    }

    #[test]
    fn inlined_ends_render_in_parentheses() {
        let query = Relate::new(person(), "likes", Expr::none())
            .build_with(BuildOptions::new().inline_trusted_values())
            .unwrap();
        assert_eq!(query.sql(), "RELATE (person:tobie)->likes->(NONE)");
    }

    #[test]
    fn an_expression_edge_renders_bare_as_a_parameter_and_grouped_otherwise() {
        let query = Relate::new(person(), Expr::param("edge"), person())
            .build()
            .unwrap();
        assert_eq!(query.sql(), "RELATE $qb_0->$edge->$qb_1");
        let table = Expr::function("type::table", [Expr::value("likes")]);
        let query = Relate::new(person(), table, person()).build().unwrap();
        assert_eq!(query.sql(), "RELATE $qb_0->(type::table($qb_1))->$qb_2");
    }

    #[test]
    fn a_table_edge_is_escaped_and_an_empty_one_fails() {
        let query = Relate::new(person(), String::from("user-likes"), person())
            .build()
            .unwrap();
        assert_eq!(query.sql(), "RELATE $qb_0->`user-likes`->$qb_1");
        let query = Relate::new(person(), Table::from("likes"), person())
            .build()
            .unwrap();
        assert_eq!(query.sql(), "RELATE $qb_0->likes->$qb_1");
        let error = Relate::new(person(), "", person()).build().unwrap_err();
        assert!(matches!(
            error,
            QueryError::EmptyName {
                clause: "relate",
                ..
            }
        ));
    }

    #[test]
    fn a_relate_is_a_statement_an_expression_and_a_target() {
        fn assert_traits<T: Statement + TopLevelStatement + IntoExpr + Into<Target>>() {}
        assert_traits::<Relate>();
        let relate = Relate::new(Expr::param("a"), "likes", Expr::param("b"));
        let nested = Select::all().from(relate.clone()).build().unwrap();
        assert_eq!(nested.sql(), "SELECT * FROM (RELATE $a->likes->$b)");
        let _ = Block::from(relate.clone());
        let _ = Batch::new().statement(relate);
    }

    #[test]
    fn debug_redacts_bound_values() {
        let relate = Relate::new("hunter2", "likes", person());
        let debug = format!("{relate:?}");
        assert!(debug.contains("<redacted>"), "{debug}");
        assert!(!debug.contains("hunter2"), "{debug}");
    }

    #[test]
    fn relate_and_edge_are_send_and_sync() {
        fn assert_send_sync<T: Send + Sync + Clone + fmt::Debug>() {}
        assert_send_sync::<Relate>();
        assert_send_sync::<Edge>();
    }
}
