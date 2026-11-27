use crate::query::sql_writer::SqlWriter;
use crate::query::{Expr, Field, QueryError, Raw};
use crate::types::{RecordId, Table};

/// What a statement reads or writes: a table, a record, a path or a
/// parameter, a raw fragment, or a nested statement.
///
/// | Target | SurrealQL |
/// |---|---|
/// | `Target::from("person")` | `person` |
/// | `Target::from("user-archive")` | `` `user-archive` `` |
/// | `Target::from(RecordId::new("person", "tobie"))` | `$qb_0`, with `qb_0` bound to the record |
/// | `Target::from(Expr::value(record).outgoing("likes"))` | `$qb_0->likes` |
/// | `Target::from(Expr::param("people"))` | `$people` |
/// | `Target::from(Raw::new("person:1..3"))` | `person:1..3` |
///
/// A string is always a table name, escaped like a field part:
/// `"person:tobie"` is the table `` `person:tobie` ``, not a record. Use a
/// [`RecordId`] for a record; its key may be a range
/// (`RecordIdKeyRange::from(1..3)`). An empty table name makes `build`
/// fail with [`QueryError::EmptyName`].
///
/// The statements take one target or a list of them through
/// [`IntoTargets`]. `Debug` prints each bound value as `<redacted>`.
///
/// ```
/// use surrealdb_extra::query::{Expr, Target};
/// use surrealdb_extra::types::{RecordId, RecordIdKeyRange};
///
/// let table = Target::from("person");
/// let record = Target::from(RecordId::new("person", "tobie"));
/// let range = Target::from(RecordId::new("person", RecordIdKeyRange::from(1..3)));
/// let likes = Target::from(Expr::value(RecordId::new("person", "tobie")).outgoing("likes"));
/// # let _ = (table, record, range, likes);
/// ```
#[derive(Clone, Debug)]
pub struct Target {
    kind: Kind,
}

#[derive(Clone, Debug)]
enum Kind {
    Table(String),
    Expr(Expr),
}

impl Target {
    /// Writes the targets joined with `, `, or fails on an empty list,
    /// naming `clause`.
    #[cfg_attr(
        not(test),
        expect(dead_code, reason = "the builders of T-10 to T-13 call it")
    )]
    pub(crate) fn render_all(
        targets: &[Self], writer: &mut SqlWriter, clause: &'static str,
    ) -> Result<(), QueryError> {
        if targets.is_empty() {
            return Err(QueryError::EmptyList { clause });
        }
        for (position, target) in targets.iter().enumerate() {
            if position > 0 {
                writer.push_str(", ");
            }
            target.render(writer, clause)?;
        }
        Ok(())
    }

    fn render(&self, writer: &mut SqlWriter, clause: &'static str) -> Result<(), QueryError> {
        match &self.kind {
            Kind::Table(name) => {
                if name.is_empty() {
                    return Err(QueryError::EmptyName {
                        kind: "table name",
                        input: String::new(),
                        clause,
                    });
                }
                writer.push_name(name);
                Ok(())
            }
            Kind::Expr(expr) => expr.render(writer, clause),
        }
    }
}

impl From<&str> for Target {
    fn from(table: &str) -> Self {
        Self::from(Table::from(table))
    }
}

impl From<String> for Target {
    fn from(table: String) -> Self {
        Self::from(Table::from(table))
    }
}

impl From<Table> for Target {
    fn from(table: Table) -> Self {
        Self {
            kind: Kind::Table(table.into_string()),
        }
    }
}

impl From<RecordId> for Target {
    fn from(record: RecordId) -> Self {
        Self::from(Expr::value(record))
    }
}

impl From<Field> for Target {
    fn from(field: Field) -> Self {
        Self::from(Expr::from(field))
    }
}

impl From<Expr> for Target {
    fn from(expr: Expr) -> Self {
        Self {
            kind: Kind::Expr(expr),
        }
    }
}

impl From<Raw> for Target {
    fn from(raw: Raw) -> Self {
        Self::from(Expr::from(raw))
    }
}

/// One target or a list of them, as `CREATE`, `UPDATE`, `DELETE` and
/// `SELECT .. FROM` take it: anything that turns into a [`Target`], or an
/// array or a `Vec` of such items.
///
/// An empty list is kept as given: `build` fails with
/// [`QueryError::EmptyList`], naming the clause.
///
/// The trait is sealed: only this crate implements it.
pub trait IntoTargets: sealed::Sealed {}

pub(crate) mod sealed {
    use super::Target;

    pub trait Sealed {
        /// The targets, in the order given.
        fn into_targets(self) -> Vec<Target>;
    }
}

impl<T: Into<Target>> sealed::Sealed for T {
    fn into_targets(self) -> Vec<Target> {
        vec![self.into()]
    }
}

impl<T: Into<Target>> IntoTargets for T {}

impl<T: Into<Target>, const N: usize> sealed::Sealed for [T; N] {
    fn into_targets(self) -> Vec<Target> {
        self.into_iter().map(Into::into).collect()
    }
}

impl<T: Into<Target>, const N: usize> IntoTargets for [T; N] {}

impl<T: Into<Target>> sealed::Sealed for Vec<T> {
    fn into_targets(self) -> Vec<Target> {
        self.into_iter().map(Into::into).collect()
    }
}

impl<T: Into<Target>> IntoTargets for Vec<T> {}

#[cfg(test)]
mod tests {
    use super::sealed::Sealed;
    use super::*;
    use crate::query::Query;
    use crate::types::{RecordIdKeyRange, SurrealValue, Variables};

    fn built(targets: impl IntoTargets) -> Result<Query, QueryError> {
        let mut writer = SqlWriter::new();
        Target::render_all(&targets.into_targets(), &mut writer, "from")?;
        Ok(writer.finish())
    }

    fn assert_unbound(targets: impl IntoTargets, expected: &str) {
        let query = built(targets).unwrap();
        assert_eq!(query.sql(), expected);
        assert!(query.variables().is_empty());
    }

    fn assert_bound(target: impl Into<Target>, expected: &str, value: impl SurrealValue) {
        let query = built(target.into()).unwrap();
        assert_eq!(query.sql(), expected);
        let mut variables = Variables::new();
        variables.insert("qb_0", value.into_value());
        assert_eq!(query.variables(), &variables);
    }

    #[test]
    fn a_table_name_renders_bare_when_it_can() {
        assert_unbound("person", "person");
        assert_unbound(String::from("person"), "person");
        assert_unbound(Table::from("person"), "person");
    }

    #[test]
    fn a_table_name_is_escaped_like_a_field_part() {
        assert_unbound("user-archive", "`user-archive`");
        assert_unbound("value", "`value`");
    }

    #[test]
    fn a_table_name_with_a_colon_is_a_table_not_a_record() {
        assert_unbound("person:tobie", "`person:tobie`");
    }

    #[test]
    fn a_record_is_bound() {
        let record = RecordId::new("person", "tobie");
        assert_bound(record.clone(), "$qb_0", record);
    }

    #[test]
    fn a_record_range_is_bound() {
        let range = RecordId::new("p", RecordIdKeyRange::from(1..3));
        assert_bound(range.clone(), "$qb_0", range);
    }

    #[test]
    fn a_field_path_renders_as_its_path() {
        assert_unbound(Field::graph().outgoing("likes"), "->likes");
        assert_unbound(Field::new("friends").outgoing("likes"), "friends->likes");
    }

    #[test]
    fn an_expr_path_on_a_record_binds_the_record() {
        let record = RecordId::new("person", "tobie");
        assert_bound(
            Expr::value(record.clone()).outgoing("likes"),
            "$qb_0->likes",
            record,
        );
    }

    #[test]
    fn a_parameter_renders_as_the_parameter() {
        assert_unbound(Expr::param("name"), "$name");
    }

    #[test]
    fn a_raw_fragment_renders_as_written() {
        assert_unbound(Raw::new("person:1..3"), "person:1..3");
    }

    #[test]
    fn an_array_of_targets_joins_with_commas() {
        assert_unbound(["person", "user-archive"], "person, `user-archive`");
    }

    #[test]
    fn a_vec_of_targets_joins_with_commas() {
        assert_unbound(
            vec![Target::from("a"), Target::from(Expr::param("b"))],
            "a, $b",
        );
    }

    #[test]
    fn mixed_targets_number_their_values_in_order() {
        let query = built([
            Target::from(RecordId::new("a", 1)),
            Target::from("t"),
            Target::from(RecordId::new("b", 2)),
        ])
        .unwrap();
        assert_eq!(query.sql(), "$qb_0, t, $qb_1");
        assert_eq!(query.variables().len(), 2);
    }

    #[test]
    fn a_single_target_is_a_list_of_one() {
        assert_eq!("person".into_targets().len(), 1);
        assert_eq!(Target::from("person").into_targets().len(), 1);
    }

    #[test]
    fn an_empty_list_is_kept_for_the_builder_to_report() {
        assert!(Vec::<Target>::new().into_targets().is_empty());
        assert!(<[&str; 0]>::default().into_targets().is_empty());
        let error = built(Vec::<&str>::new()).unwrap_err();
        assert_eq!(error, QueryError::EmptyList { clause: "from" });
        assert_eq!(
            error.to_string(),
            "empty list in `from`, which needs at least one item"
        );
    }

    #[test]
    fn an_empty_table_name_fails_naming_the_clause() {
        let error = built("").unwrap_err();
        assert_eq!(error.to_string(), "empty table name in `from`");
    }

    #[test]
    fn an_empty_field_target_fails_naming_the_clause() {
        let error = built(Field::new("a..b")).unwrap_err();
        assert_eq!(
            error.to_string(),
            "empty part in field path `a..b` in `from`"
        );
    }

    #[test]
    fn target_debug_hides_bound_values() {
        let target = Target::from(RecordId::new("person", "secret_id"));
        let printed = format!("{:?}", target.clone());
        assert!(printed.contains("<redacted>"), "{printed}");
        assert!(!printed.contains("secret_id"), "{printed}");
        assert!(format!("{:?}", Target::from("person")).contains("person"));
    }
}
