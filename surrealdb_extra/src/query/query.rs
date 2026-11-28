use std::fmt;

use crate::query::redacted::RedactedMap;
use crate::types::Variables;

/// A built query: SurrealQL text and the variables to bind with it.
///
/// Every builder's `build` returns one. Send both parts with any client:
/// the SDK's `.query(sql).bind(variables)` accepts them as they are.
///
/// `Display` prints the SQL. `Debug` prints the SQL and the variable names,
/// and each value as `<redacted>`, so a query can be logged without its
/// bound data.
#[derive(Clone, PartialEq, Eq)]
pub struct Query {
    sql: String,
    variables: Variables,
}

impl Query {
    pub(crate) fn new(sql: String, variables: Variables) -> Self {
        Self { sql, variables }
    }

    /// The SurrealQL text.
    #[must_use]
    pub fn sql(&self) -> &str {
        &self.sql
    }

    /// The variables the SQL refers to, by name.
    #[must_use]
    pub fn variables(&self) -> &Variables {
        &self.variables
    }

    /// The SQL and the variables, to pass to a client.
    #[must_use]
    pub fn into_parts(self) -> (String, Variables) {
        (self.sql, self.variables)
    }

    /// The SDK query for `db`, with the SQL set and the variables bound:
    /// `db.query(sql).bind(variables)`.
    ///
    /// Chain more `.query(..)` and `.bind(..)` calls before awaiting it.
    #[cfg(feature = "surrealdb")]
    pub fn db<C: surrealdb::Connection>(
        self, db: &surrealdb::Surreal<C>,
    ) -> surrealdb::method::Query<'_, C> {
        db.query(self.sql).bind(self.variables)
    }

    /// The SDK query for the SDK transaction `transaction`, with the SQL set
    /// and the variables bound: `transaction.query(sql).bind(variables)`.
    ///
    /// It runs inside that transaction, like [`db`](Self::db) runs on a
    /// client. Chain more `.query(..)` and `.bind(..)` calls before awaiting
    /// it.
    #[cfg(feature = "surrealdb")]
    pub fn db_transaction<C: surrealdb::Connection>(
        self, transaction: &surrealdb::method::Transaction<C>,
    ) -> surrealdb::method::Query<'_, C> {
        transaction.query(self.sql).bind(self.variables)
    }
}

impl fmt::Display for Query {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.sql)
    }
}

impl fmt::Debug for Query {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("Query")
            .field("sql", &self.sql)
            .field(
                "variables",
                &RedactedMap(self.variables.iter().map(|(name, _)| name)),
            )
            .finish()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::SurrealValue;

    fn sample() -> Query {
        let mut variables = Variables::new();
        variables.insert("qb_0", "hunter2-secret".to_string());
        variables.insert("qb_1", 42_i64);
        Query::new(
            "SELECT * FROM person WHERE password = $qb_0 AND age = $qb_1".to_string(),
            variables,
        )
    }

    #[test]
    fn accessors_return_the_parts_the_query_was_made_from() {
        let query = sample();
        assert_eq!(
            query.sql(),
            "SELECT * FROM person WHERE password = $qb_0 AND age = $qb_1"
        );
        assert_eq!(query.variables().len(), 2);
        assert_eq!(
            query.variables().get("qb_0"),
            Some(&"hunter2-secret".to_string().into_value())
        );

        let expected_variables = query.variables().clone();
        let (sql, variables) = query.into_parts();
        assert_eq!(
            sql,
            "SELECT * FROM person WHERE password = $qb_0 AND age = $qb_1"
        );
        assert_eq!(variables, expected_variables);
    }

    #[test]
    fn display_prints_exactly_the_sql() {
        assert_eq!(
            sample().to_string(),
            "SELECT * FROM person WHERE password = $qb_0 AND age = $qb_1"
        );
    }

    #[test]
    fn debug_shows_sql_and_variable_names_but_redacts_values() {
        let debug = format!("{:?}", sample());
        assert_eq!(
            debug,
            "Query { sql: \"SELECT * FROM person WHERE password = $qb_0 AND age = $qb_1\", \
             variables: {\"qb_0\": <redacted>, \"qb_1\": <redacted>} }"
        );
        assert!(!debug.contains("hunter2"));
        assert!(!debug.contains("42"));

        let pretty = format!("{:#?}", sample());
        assert!(pretty.contains("\"qb_0\": <redacted>"));
        assert!(!pretty.contains("hunter2"));
    }

    #[test]
    fn debug_of_a_query_without_variables_shows_an_empty_map() {
        let query = Query::new("RETURN 1".to_string(), Variables::new());
        assert_eq!(
            format!("{query:?}"),
            "Query { sql: \"RETURN 1\", variables: {} }"
        );
    }

    #[test]
    fn clones_are_equal_and_different_parts_are_not() {
        let query = sample();
        assert_eq!(query.clone(), query);
        assert_ne!(query, Query::new(query.sql().to_string(), Variables::new()));
        assert_ne!(
            query,
            Query::new("RETURN 1".to_string(), query.variables().clone())
        );
    }

    #[test]
    fn query_is_send_and_sync() {
        fn assert_send_sync<T: Send + Sync>() {}
        assert_send_sync::<Query>();
    }
}
