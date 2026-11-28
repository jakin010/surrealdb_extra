use crate::query::sql_writer::SqlWriter;
use crate::query::{Expr, QueryError, Target};
use crate::types::Table;

/// A table, as `INSERT INTO` and `LIVE SELECT .. FROM` take it: a table
/// name, or a parameter that holds the table.
///
/// | TableRef | SurrealQL |
/// |---|---|
/// | `TableRef::from("person")` | `person` |
/// | `TableRef::from("user-archive")` | `` `user-archive` `` |
/// | `TableRef::param("table")` | `$table` |
///
/// A string is always a table name, escaped like one. An empty table name
/// or parameter name makes `build` fail with [`QueryError::EmptyName`],
/// and a parameter name that starts with `qb_`, the prefix of the
/// generated variables, or with the
/// [`BuildOptions::prefix`](crate::query::BuildOptions::prefix) of the
/// build, with [`QueryError::ReservedPrefix`].
///
/// ```
/// use surrealdb_extra::query::TableRef;
/// use surrealdb_extra::types::Table;
///
/// let name = TableRef::from("person");
/// let table = TableRef::from(Table::from("person"));
/// let param = TableRef::param("table");
/// # let _ = (name, table, param);
/// ```
#[derive(Clone, Debug)]
pub struct TableRef {
    target: Target,
}

impl TableRef {
    /// A parameter that holds the table: `$name`, or `` $`odd name` `` when
    /// the name isn't an identifier, as [`Expr::param`] writes it.
    pub fn param(name: impl Into<String>) -> Self {
        Self {
            target: Target::from(Expr::param(name)),
        }
    }

    /// Writes the table name or the parameter, or fails on an empty or
    /// reserved name, naming `clause`.
    #[cfg_attr(
        not(test),
        expect(dead_code, reason = "Insert and Live call it from T-08")
    )]
    pub(crate) fn render(
        &self, writer: &mut SqlWriter, clause: &'static str,
    ) -> Result<(), QueryError> {
        self.target.render(writer, clause)
    }
}

impl From<&str> for TableRef {
    fn from(table: &str) -> Self {
        Self::from(Table::from(table))
    }
}

impl From<String> for TableRef {
    fn from(table: String) -> Self {
        Self::from(Table::from(table))
    }
}

impl From<Table> for TableRef {
    fn from(table: Table) -> Self {
        Self {
            target: Target::from(table),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rendered(table: impl Into<TableRef>, clause: &'static str) -> Result<String, QueryError> {
        let mut writer = SqlWriter::new();
        table.into().render(&mut writer, clause)?;
        let query = writer.finish();
        assert!(query.variables().is_empty());
        Ok(query.sql().to_string())
    }

    #[test]
    fn a_plain_table_name_renders_bare() {
        assert_eq!(rendered("person", "insert").unwrap(), "person");
        assert_eq!(
            rendered(String::from("person"), "insert").unwrap(),
            "person"
        );
        assert_eq!(rendered(Table::from("person"), "insert").unwrap(), "person");
    }

    #[test]
    fn a_table_name_that_needs_escaping_renders_in_backticks() {
        assert_eq!(
            rendered("user-archive", "insert").unwrap(),
            "`user-archive`"
        );
        assert_eq!(rendered("select", "insert").unwrap(), "`select`");
        assert_eq!(rendered("person:tobie", "live").unwrap(), "`person:tobie`");
        assert_eq!(rendered("a`b", "live").unwrap(), "`a\\`b`");
    }

    #[test]
    fn a_param_renders_as_a_parameter() {
        assert_eq!(
            rendered(TableRef::param("table"), "insert").unwrap(),
            "$table"
        );
        assert_eq!(
            rendered(TableRef::param("limit"), "insert").unwrap(),
            "$limit"
        );
        assert_eq!(
            rendered(TableRef::param("odd name"), "live").unwrap(),
            "$`odd name`"
        );
    }

    #[test]
    fn an_empty_table_name_fails_naming_the_clause() {
        for clause in ["insert", "live"] {
            let error = rendered("", clause).unwrap_err();
            assert_eq!(
                error,
                QueryError::EmptyName {
                    kind: "table name",
                    input: String::new(),
                    clause,
                }
            );
            assert_eq!(error.to_string(), format!("empty table name in `{clause}`"));
        }
    }

    #[test]
    fn an_empty_param_name_fails_naming_the_clause() {
        for clause in ["insert", "live"] {
            let error = rendered(TableRef::param(""), clause).unwrap_err();
            assert_eq!(
                error,
                QueryError::EmptyName {
                    kind: "parameter name",
                    input: String::new(),
                    clause,
                }
            );
            assert_eq!(
                error.to_string(),
                format!("empty parameter name in `{clause}`")
            );
        }
    }

    #[test]
    fn a_param_name_with_the_generated_prefix_is_reserved() {
        let error = rendered(TableRef::param("qb_0"), "insert").unwrap_err();
        assert_eq!(
            error,
            QueryError::ReservedPrefix {
                name: "qb_0".to_string(),
                prefix: "qb_".to_string(),
            }
        );
    }

    #[test]
    fn a_param_name_with_the_set_prefix_is_reserved() {
        let options = crate::query::BuildOptions::new().prefix("adult");
        let mut writer = SqlWriter::from_options(options).unwrap();
        let error = TableRef::param("adult_x")
            .render(&mut writer, "insert")
            .unwrap_err();
        assert_eq!(
            error,
            QueryError::ReservedPrefix {
                name: "adult_x".to_string(),
                prefix: "adult_".to_string(),
            }
        );
        assert_eq!(
            rendered(TableRef::param("adult_x"), "insert").unwrap(),
            "$adult_x"
        );
    }

    #[test]
    fn a_cloned_table_ref_renders_the_same() {
        let table = TableRef::param("table");
        assert_eq!(
            rendered(table.clone(), "live").unwrap(),
            rendered(table, "live").unwrap()
        );
    }
}
