use std::fmt;
use std::marker::PhantomData;

use super::{InsertData, InsertInto, InsertValue};
use crate::query::sql_writer::SqlWriter;
use crate::query::statement::sealed::Sealed;
use crate::query::{BuildOptions, Expr, IntoExpr, Query, QueryError, Statement, TableRef, Target};

/// An `INSERT` statement.
///
/// The data form is part of the type, `D`: one value
/// ([`InsertValue`]) or a field list with rows
/// ([`InsertRows`](super::InsertRows)).
///
/// A builder nests in an expression or as a target, in parentheses, its
/// values numbered on from the outer query's. `Debug` prints each bound
/// value as `<redacted>`.
pub struct Insert<D: InsertData> {
    relation: bool,
    table: Option<TableRef>,
    state: PhantomData<fn() -> D>,
}

impl Insert<InsertValue> {
    /// Starts an `INSERT INTO table`: a table name, or
    /// [`TableRef::param`].
    #[must_use]
    pub fn into(table: impl Into<TableRef>) -> InsertInto {
        InsertInto {
            relation: false,
            table: Some(table.into()),
        }
    }

    /// Starts an `INSERT RELATION INTO table`.
    #[must_use]
    pub fn relation_into(table: impl Into<TableRef>) -> InsertInto {
        InsertInto {
            relation: true,
            table: Some(table.into()),
        }
    }

    /// Starts an `INSERT` without `INTO`: each row's `id` names its table.
    #[must_use]
    pub fn without_into() -> InsertInto {
        InsertInto {
            relation: false,
            table: None,
        }
    }

    /// Starts an `INSERT RELATION` without `INTO`: each row's `id` names its
    /// table.
    #[must_use]
    pub fn relation_without_into() -> InsertInto {
        InsertInto {
            relation: true,
            table: None,
        }
    }
}

impl<D: InsertData> Insert<D> {
    #[cfg_attr(
        not(test),
        expect(
            dead_code,
            reason = "T-10's data methods build an Insert from an InsertInto"
        )
    )]
    pub(super) fn from_into(into: InsertInto) -> Self {
        Self {
            relation: into.relation,
            table: into.table,
            state: PhantomData,
        }
    }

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

impl<D: InsertData> Clone for Insert<D> {
    fn clone(&self) -> Self {
        Self {
            relation: self.relation,
            table: self.table.clone(),
            state: PhantomData,
        }
    }
}

impl<D: InsertData> fmt::Debug for Insert<D> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("Insert")
            .field("relation", &self.relation)
            .field("table", &self.table)
            .finish()
    }
}

impl<D: InsertData> Sealed for Insert<D> {
    #[expect(
        private_interfaces,
        reason = "only this crate implements or calls it; outside the crate the trait can't be named"
    )]
    fn render(&self, writer: &mut SqlWriter) -> Result<(), QueryError> {
        writer.push_str(if self.relation {
            "INSERT RELATION"
        } else {
            "INSERT"
        });
        if let Some(table) = &self.table {
            writer.push_str(" INTO ");
            table.render(writer, "insert")?;
        }
        Ok(())
    }
}

impl<D: InsertData> Statement for Insert<D> {}

impl<D: InsertData + 'static> IntoExpr for Insert<D> {
    fn into_expr(self) -> Expr {
        Expr::from_statement(self)
    }
}

impl<D: InsertData + 'static> From<Insert<D>> for Target {
    fn from(insert: Insert<D>) -> Self {
        Self::from(Expr::from_statement(insert))
    }
}

#[cfg(test)]
mod tests {
    use super::super::InsertRows;
    use super::*;
    use crate::query::{Batch, Block, Select, TopLevelStatement};

    fn built(into: InsertInto) -> String {
        Insert::<InsertValue>::from_into(into)
            .build()
            .unwrap()
            .sql()
            .to_string()
    }

    #[test]
    fn into_needs_no_type_annotation() {
        let into = Insert::into("person");
        assert!(format!("{into:?}").starts_with("InsertInto"));
    }

    #[test]
    fn each_constructor_renders_its_keywords() {
        assert_eq!(built(Insert::into("person")), "INSERT INTO person");
        assert_eq!(
            built(Insert::relation_into("likes")),
            "INSERT RELATION INTO likes"
        );
        assert_eq!(built(Insert::without_into()), "INSERT");
        assert_eq!(built(Insert::relation_without_into()), "INSERT RELATION");
        assert_eq!(
            built(Insert::into(TableRef::param("table"))),
            "INSERT INTO $table"
        );
    }

    #[test]
    fn an_empty_table_name_fails_naming_insert() {
        let error = Insert::<InsertRows>::from_into(Insert::into(""))
            .build()
            .unwrap_err();
        assert!(matches!(
            error,
            QueryError::EmptyName {
                clause: "insert",
                ..
            }
        ));
    }

    #[test]
    fn an_insert_is_a_statement_an_expression_and_a_target() {
        fn assert_traits<T: Statement + TopLevelStatement + IntoExpr + Into<Target>>() {}
        assert_traits::<Insert<InsertValue>>();
        assert_traits::<Insert<InsertRows>>();
        let insert = Insert::<InsertValue>::from_into(Insert::into("person"));
        let nested = Select::all()
            .from(insert.clone())
            .condition(Expr::field("a").eq(insert.clone()))
            .build()
            .unwrap();
        assert_eq!(
            nested.sql(),
            "SELECT * FROM (INSERT INTO person) WHERE a = (INSERT INTO person)"
        );
        let _ = Block::from(insert.clone());
        let _ = Batch::new().statement(insert);
    }

    #[test]
    fn insert_types_are_send_and_sync() {
        fn assert_send_sync<T: Send + Sync + Clone + fmt::Debug>() {}
        assert_send_sync::<Insert<InsertValue>>();
        assert_send_sync::<Insert<InsertRows>>();
        assert_send_sync::<InsertInto>();
        assert_send_sync::<super::super::InsertFields>();
    }
}
