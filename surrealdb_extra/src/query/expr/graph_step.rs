use crate::types::Table;

/// One step of a graph path: the edge tables that `outgoing`, `incoming`
/// and `both` follow.
///
/// A step is a table name (`&str`, `String` or [`Table`]), several tables
/// ([`GraphStep::tables`]) or any table ([`GraphStep::any`], `?`).
///
/// ```
/// use surrealdb_extra::query::GraphStep;
///
/// let likes = GraphStep::from("likes");
/// let either = GraphStep::tables(["likes", "follows"]);
/// let any = GraphStep::any();
/// # let _ = (likes, either, any);
/// ```
#[derive(Clone, Debug)]
pub struct GraphStep {
    #[cfg_attr(
        not(test),
        expect(dead_code, reason = "T-18 renders the step in the graph methods")
    )]
    tables: Tables,
}

#[derive(Clone, Debug)]
enum Tables {
    Any,
    List(
        #[cfg_attr(
            not(test),
            expect(dead_code, reason = "T-18 renders the step in the graph methods")
        )]
        Vec<Table>,
    ),
}

impl GraphStep {
    /// A step through any of the tables: `->(likes, follows)`.
    #[must_use]
    pub fn tables<I>(tables: I) -> Self
    where
        I: IntoIterator,
        I::Item: Into<Table>,
    {
        Self {
            tables: Tables::List(tables.into_iter().map(Into::into).collect()),
        }
    }

    /// A step through any table: `->?`.
    #[must_use]
    pub fn any() -> Self {
        Self {
            tables: Tables::Any,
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
        Self {
            tables: Tables::List(vec![table]),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_table_name_is_a_step_through_one_table() {
        for step in [
            GraphStep::from("likes"),
            GraphStep::from(String::from("likes")),
            GraphStep::from(Table::from("likes")),
        ] {
            assert!(
                matches!(&step.tables, Tables::List(tables) if tables == &[Table::from("likes")])
            );
        }
    }

    #[test]
    fn tables_and_any_keep_their_tables() {
        let step = GraphStep::tables(["likes", "follows"]);
        assert!(matches!(&step.tables, Tables::List(tables) if tables.len() == 2));
        assert!(matches!(GraphStep::any().tables, Tables::Any));
    }

    #[test]
    fn graph_step_is_send_sync_and_clone() {
        fn assert_traits<T: Send + Sync + Clone>() {}
        assert_traits::<GraphStep>();
    }
}
