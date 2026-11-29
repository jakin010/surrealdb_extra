use std::collections::BTreeSet;

use super::{BuildOptions, Query, QueryError};
use crate::types::{Array, Object, RecordId, RecordIdKey, SurrealValue, ToSql, Value, Variables};

/// The prefix of the variables the writer generates for bound values.
pub(crate) const GENERATED_PREFIX: &str = "qb_";

/// The variables SurrealDB refuses to set: "'auth' is a protected variable".
pub(crate) const PROTECTED_NAMES: [&str; 4] = ["access", "auth", "token", "session"];

/// Collects the SurrealQL text and the variables while a query renders.
///
/// Every builder renders into one writer, subqueries included, so the
/// generated `$qb_<n>` numbers follow the order of the rendered text. It has
/// no `Debug`: the variables may hold secrets.
pub(crate) struct SqlWriter {
    sql: String,
    variables: Variables,
    next_generated: usize,
    /// The names a `LET` has set, which no raw fragment may bind.
    let_names: BTreeSet<String>,
    /// `qb_`, or the prefix the options set, with its trailing `_`.
    generated_prefix: String,
    inline_values: bool,
    /// Inside an `IF` used as a value where a `RETURN` gives a wrong
    /// result: the clause that value sits in.
    if_value_clause: Option<&'static str>,
    /// Set just before an expression that is the whole value of a per-row
    /// clause or a statement; that expression takes it.
    whole_value: bool,
}

impl SqlWriter {
    /// A writer for `options`, or [`QueryError::InvalidPrefix`] for an
    /// invalid prefix.
    pub(crate) fn from_options(options: BuildOptions) -> Result<Self, QueryError> {
        let inline_values = options.inlines_values();
        let generated_prefix = options.generated_prefix()?;
        Ok(Self {
            sql: String::new(),
            variables: Variables::new(),
            next_generated: 0,
            let_names: BTreeSet::new(),
            generated_prefix,
            inline_values,
            if_value_clause: None,
            whole_value: false,
        })
    }

    /// A writer with the default options, for the unit tests.
    #[cfg(test)]
    pub(crate) fn new() -> Self {
        Self {
            sql: String::new(),
            variables: Variables::new(),
            next_generated: 0,
            let_names: BTreeSet::new(),
            generated_prefix: GENERATED_PREFIX.to_string(),
            inline_values: false,
            if_value_clause: None,
            whole_value: false,
        }
    }

    /// The clause of the innermost `IF` used as a value that a `RETURN`
    /// would end the wrong statement in, or `None` where a `RETURN` is
    /// fine.
    pub(crate) fn if_value_clause(&self) -> Option<&'static str> {
        self.if_value_clause
    }

    /// Sets the clause [`if_value_clause`](Self::if_value_clause) gives,
    /// returning the one before, to put back afterwards.
    pub(crate) fn replace_if_value_clause(
        &mut self, clause: Option<&'static str>,
    ) -> Option<&'static str> {
        std::mem::replace(&mut self.if_value_clause, clause)
    }

    /// Marks the next expression as a whole per-row value or a statement.
    pub(crate) fn mark_whole_value(&mut self) {
        self.whole_value = true;
    }

    /// Whether the expression starting now was marked as a whole value,
    /// clearing the mark so its parts aren't.
    pub(crate) fn take_whole_value(&mut self) -> bool {
        std::mem::take(&mut self.whole_value)
    }

    /// Whether the options write values into the text instead of binding
    /// them.
    pub(crate) fn inlines_values(&self) -> bool {
        self.inline_values
    }

    /// Fails with [`QueryError::ReservedPrefix`] when a user-chosen
    /// variable name starts with `qb_` or with the options' prefix.
    pub(crate) fn check_reserved_prefix(&self, name: &str) -> Result<(), QueryError> {
        for prefix in [GENERATED_PREFIX, self.generated_prefix.as_str()] {
            if name.starts_with(prefix) {
                return Err(QueryError::ReservedPrefix {
                    name: name.to_string(),
                    prefix: prefix.to_string(),
                });
            }
        }
        Ok(())
    }

    /// Writes SurrealQL text as it is: keywords, operators, punctuation.
    pub(crate) fn push_str(&mut self, text: &str) {
        self.sql.push_str(text);
    }

    /// Writes a table name, field part or alias: bare when SurrealQL reads
    /// it as that name, in backticks otherwise. The caller rejects an empty
    /// name first, naming the clause.
    pub(crate) fn push_name(&mut self, name: &str) {
        self.sql.push_str(&escape_name(name));
    }

    /// Writes `$name`, in backticks after the `$` unless it is an
    /// identifier. After `$` the lexer reads no keyword, so `$limit` stays
    /// bare.
    pub(crate) fn push_parameter_name(&mut self, name: &str) {
        self.sql.push('$');
        if is_identifier(name) {
            self.sql.push_str(name);
        } else {
            self.sql.push_str(&backticked(name));
        }
    }

    /// Checks the name a `LET` or `FOR` sets, then writes `$name` and
    /// remembers the name. It fails with [`QueryError::EmptyName`] naming
    /// `clause` for an empty name, [`QueryError::ReservedPrefix`] for `qb_`
    /// or the options' prefix, [`QueryError::ProtectedVariable`] for a name
    /// SurrealDB refuses to set, and [`QueryError::LetShadowsBinding`] when
    /// a raw fragment of the same query binds it, before or after: the
    /// binding and the statement would both set it. Reserved names are
    /// rejected first, so every user-named variable is a raw binding.
    pub(crate) fn push_variable_name(
        &mut self, name: &str, clause: &'static str,
    ) -> Result<(), QueryError> {
        if name.is_empty() {
            return Err(QueryError::EmptyName {
                kind: "variable name",
                input: String::new(),
                clause,
            });
        }
        self.check_reserved_prefix(name)?;
        if PROTECTED_NAMES.contains(&name) {
            return Err(QueryError::ProtectedVariable {
                name: name.to_string(),
            });
        }
        if self.variables.get(name).is_some() {
            return Err(QueryError::LetShadowsBinding {
                name: name.to_string(),
            });
        }
        self.let_names.insert(name.to_string());
        self.push_parameter_name(name);
        Ok(())
    }

    /// Binds a value as the next generated variable and writes `$qb_<n>`,
    /// or writes the value itself when the options inline values.
    pub(crate) fn push_value(&mut self, value: impl SurrealValue) {
        if self.inline_values {
            self.push_inlined(&value.into_value());
            return;
        }
        let name = format!("{}{}", self.generated_prefix, self.next_generated);
        self.next_generated += 1;
        self.sql.push('$');
        self.sql.push_str(&name);
        self.variables.insert(name, value);
    }

    /// Writes a value as SurrealQL text that reads back as the same value.
    /// `ToSql` mostly does, but writes a table bare, which SurrealDB reads
    /// as a field, and writes some object keys and record ids SurrealDB
    /// can't parse. A table becomes `type::table('name')`, and arrays,
    /// objects and record ids are walked so their parts are fixed too.
    pub(crate) fn push_inlined(&mut self, value: &Value) {
        match value {
            Value::Table(table) => {
                self.sql.push_str("type::table(");
                self.sql
                    .push_str(&Value::String(table.as_str().to_string()).to_sql());
                self.sql.push(')');
            }
            Value::Array(array) => self.push_inlined_array(array),
            Value::Object(object) => self.push_inlined_object(object),
            Value::RecordId(record_id) => self.push_inlined_record_id(record_id),
            value => self.sql.push_str(&value.to_sql()),
        }
    }

    /// The text [`push_inlined`](Self::push_inlined) writes for `value`.
    pub(crate) fn inlined_text(value: &Value) -> String {
        let mut writer = Self {
            sql: String::new(),
            variables: Variables::new(),
            next_generated: 0,
            let_names: BTreeSet::new(),
            generated_prefix: String::new(),
            inline_values: true,
            if_value_clause: None,
            whole_value: false,
        };
        writer.push_inlined(value);
        writer.sql
    }

    fn push_inlined_array(&mut self, array: &Array) {
        self.sql.push('[');
        for (position, element) in array.iter().enumerate() {
            if position > 0 {
                self.sql.push_str(", ");
            }
            self.push_inlined(element);
        }
        self.sql.push(']');
    }

    fn push_inlined_object(&mut self, object: &Object) {
        if object.is_empty() {
            self.sql.push_str("{}");
            return;
        }
        self.sql.push_str("{ ");
        for (position, (key, element)) in object.iter().enumerate() {
            if position > 0 {
                self.sql.push_str(", ");
            }
            self.sql.push_str(&object_key(key));
            self.sql.push_str(": ");
            self.push_inlined(element);
        }
        self.sql.push_str(" }");
    }

    /// `ToSql` writes a keyword table (`select:x`) and a `NaN` or `Infinity`
    /// key bare, which SurrealDB fails to parse.
    fn push_inlined_record_id(&mut self, record_id: &RecordId) {
        self.sql.push_str(&escape_name(record_id.table.as_str()));
        self.sql.push(':');
        match &record_id.key {
            RecordIdKey::String(key) if key == "NaN" || key == "Infinity" => {
                self.sql.push_str(&backticked(key));
            }
            RecordIdKey::Array(array) => self.push_inlined_array(array),
            RecordIdKey::Object(object) => self.push_inlined_object(object),
            key => self.sql.push_str(&key.to_sql()),
        }
    }

    /// Binds a value under a name the user chose, without writing text: the
    /// user's own text refers to it. The same name bound again with the same
    /// value is bound once; a name a `LET` of the query sets can't be bound.
    pub(crate) fn bind(&mut self, name: &str, value: impl SurrealValue) -> Result<(), QueryError> {
        if !is_identifier(name) {
            return Err(QueryError::InvalidBindName {
                name: name.to_string(),
            });
        }
        self.check_reserved_prefix(name)?;
        if self.let_names.contains(name) {
            return Err(QueryError::LetShadowsBinding {
                name: name.to_string(),
            });
        }
        let value = value.into_value();
        match self.variables.get(name) {
            Some(bound) if Self::is_same_value(bound, &value) => Ok(()),
            Some(_) => Err(QueryError::ConflictingBinding {
                name: name.to_string(),
            }),
            None => {
                self.variables.insert(name, value);
                Ok(())
            }
        }
    }

    pub(crate) fn finish(self) -> Query {
        Query::new(self.sql, self.variables)
    }

    /// `Value`'s `==` widens numbers, so `1`, `1.0` and `1dec` (and `0.0` and
    /// `-0.0`) compare equal, yet SurrealQL tells them apart. Their SurrealQL
    /// text keeps the number type and the sign.
    fn is_same_value(bound: &Value, value: &Value) -> bool {
        bound == value && bound.to_sql() == value.to_sql()
    }
}

/// Quotes a table, field or alias name as the builders write it: bare when
/// SurrealQL reads it as that name, in backticks otherwise, with `` ` `` and
/// `\` escaped.
///
/// For a name spliced into [`Raw`](crate::query::Raw) text. An empty name
/// gives ``` `` ```, which SurrealDB rejects.
///
/// ```
/// use surrealdb_extra::query::escape_name;
///
/// assert_eq!(escape_name("person"), "person");
/// assert_eq!(escape_name("user-archive"), "`user-archive`");
/// assert_eq!(escape_name("value"), "`value`");
/// ```
pub fn escape_name(name: &str) -> String {
    if is_bare_name(name) {
        name.to_string()
    } else {
        backticked(name)
    }
}

fn backticked(name: &str) -> String {
    let mut quoted = String::with_capacity(name.len() + 2);
    quoted.push('`');
    for character in name.chars() {
        if matches!(character, '`' | '\\') {
            quoted.push('\\');
        }
        quoted.push(character);
    }
    quoted.push('`');
    quoted
}

/// An object key as SurrealQL reads it: bare when it is an identifier,
/// keywords included, but `NaN` and `Infinity`, which the lexer reads as
/// numbers; a single-quoted string otherwise.
pub(crate) fn object_key(key: &str) -> String {
    if is_identifier(key) && key != "NaN" && key != "Infinity" {
        return key.to_string();
    }
    let mut quoted = String::with_capacity(key.len() + 2);
    quoted.push('\'');
    for character in key.chars() {
        if matches!(character, '\'' | '\\') {
            quoted.push('\\');
        }
        quoted.push(character);
    }
    quoted.push('\'');
    quoted
}

/// Whether `text` matches `[A-Za-z_][A-Za-z0-9_]*`.
pub(crate) fn is_identifier(text: &str) -> bool {
    let mut bytes = text.bytes();
    bytes
        .next()
        .is_some_and(|first| first.is_ascii_alphabetic() || first == b'_')
        && bytes.all(|byte| byte.is_ascii_alphanumeric() || byte == b'_')
}

/// Whether SurrealQL reads `name` bare as a name: an identifier that is no
/// keyword, and not `NaN` or `Infinity`, which the lexer reads as numbers
/// (spelled exactly so; `nan` is an identifier).
fn is_bare_name(name: &str) -> bool {
    is_identifier(name) && !is_keyword(name) && name != "NaN" && name != "Infinity"
}

/// Whether `name` spells a keyword, compared ASCII case-insensitively as the
/// lexer does.
fn is_keyword(name: &str) -> bool {
    KEYWORDS
        .binary_search_by(|keyword| {
            keyword
                .bytes()
                .cmp(name.bytes().map(|byte| byte.to_ascii_uppercase()))
        })
        .is_ok()
}

/// SurrealQL's keywords and their other spellings, upper case and sorted by
/// byte. Copied from `KW_TEXT` and `ALIASES` in `src/kw.rs` of
/// `surrealdb-parser-next` 4.0.0 (the same in 4.0.1).
const KEYWORDS: &[&str] = &[
    "ACCESS",
    "AFTER",
    "ALGORITHM",
    "ALL",
    "ALLINSIDE",
    "ALTER",
    "ALWAYS",
    "ANALYZER",
    "AND",
    "ANDKW",
    "ANY",
    "ANYINSIDE",
    "API",
    "ARRAY",
    "AS",
    "ASC",
    "ASCENDING",
    "ASCII",
    "ASSERT",
    "ASYNC",
    "AT",
    "AUDIENCE",
    "AUTHENTICATE",
    "AUTO",
    "BACKEND",
    "BATCH",
    "BEARER",
    "BEFORE",
    "BEGIN",
    "BINDINGS",
    "BLANK",
    "BM25",
    "BOOL",
    "BREAK",
    "BUCKET",
    "BY",
    "BYTES",
    "CAMEL",
    "CANCEL",
    "CAPABILITIES",
    "CAPACITY",
    "CASCADE",
    "CHANGEFEED",
    "CHANGES",
    "CHINESE",
    "CLASS",
    "COLLATE",
    "COLLECTION",
    "COLUMNS",
    "COMMENT",
    "COMMIT",
    "COMPACT",
    "COMPATIBILITY",
    "COMPUTED",
    "CONCURRENTLY",
    "CONFIG",
    "CONTAINS",
    "CONTAINSALL",
    "CONTAINSANY",
    "CONTAINSNONE",
    "CONTAINSNOT",
    "CONTENT",
    "CONTEXT",
    "CONTINUE",
    "COUNT",
    "CREATE",
    "DATABASE",
    "DATETIME",
    "DB",
    "DECIMAL",
    "DEFAULT",
    "DEFINE",
    "DEFINER",
    "DELETE",
    "DESC",
    "DESCENDING",
    "DIFF",
    "DIGEST",
    "DIMENSION",
    "DIST",
    "DISTANCE",
    "DROP",
    "DUPLICATE",
    "DURATION",
    "EDGENGRAM",
    "EDGES",
    "EFC",
    "ELSE",
    "END",
    "ENFORCED",
    "EVENT",
    "EXCLUDE",
    "EXISTING",
    "EXISTS",
    "EXPIRED",
    "EXPLAIN",
    "EXPUNGE",
    "EXT",
    "EXTEND_CANDIDATES",
    "EXTENSION",
    "FALLBACK",
    "FALSE",
    "FEATURE",
    "FETCH",
    "FIELD",
    "FIELDS",
    "FILE",
    "FILTERS",
    "FLEX",
    "FLEXI",
    "FLEXIBLE",
    "FLOAT",
    "FN",
    "FOR",
    "FROM",
    "FULL",
    "FULLTEXT",
    "FUNCTION",
    "FUNCTIONS",
    "GEOMETRY",
    "GET",
    "GRANT",
    "GRAPHQL",
    "GRAPHQL_ALIAS",
    "GRAPHQL_DEPRECATED",
    "GROUP",
    "HASHED_VECTOR",
    "HEADERS",
    "HIGHLIGHTS",
    "HNSW",
    "IF",
    "IGNORE",
    "IN",
    "INCLUDE",
    "INDEX",
    "INFO",
    "INLINE",
    "INSERT",
    "INSIDE",
    "INT",
    "INTERSECTS",
    "INTO",
    "INVOKER",
    "IS",
    "ISSUER",
    "JAPANESE",
    "JWKS",
    "JWT",
    "KEEP_PRUNED_CONNECTIONS",
    "KEY",
    "KILL",
    "KOREAN",
    "KV",
    "LET",
    "LIGHTWEIGHT",
    "LIMIT",
    "LINE",
    "LIVE",
    "LM",
    "LOWERCASE",
    "M",
    "M0",
    "MAPPER",
    "MATERIALIZE",
    "MAXDEPTH",
    "MERGE",
    "MIDDLEWARE",
    "MIGRATE",
    "ML",
    "MOD",
    "MODEL",
    "MODULE",
    "MULTILINE",
    "MULTIPOINT",
    "MULTIPOLYGON",
    "NAMESPACE",
    "NGRAM",
    "NO",
    "NOINDEX",
    "NONE",
    "NONEINSIDE",
    "NORMAL",
    "NOT",
    "NOTINSIDE",
    "NS",
    "NULL",
    "NUMBER",
    "NUMERIC",
    "OBJECT",
    "OMIT",
    "ON",
    "ONLY",
    "OPTION",
    "OR",
    "ORDER",
    "ORIGINAL",
    "OUT",
    "OUTSIDE",
    "OVERWRITE",
    "PARALLEL",
    "PARAM",
    "PASSHASH",
    "PASSSCRAM",
    "PASSWORD",
    "PATCH",
    "PERMISSIONS",
    "POINT",
    "POLYGON",
    "POST",
    "POSTINGS_CACHE",
    "POSTINGS_ORDER",
    "PREPARE",
    "PUNCT",
    "PURGE",
    "PUT",
    "RAND",
    "RANGE",
    "READONLY",
    "REBUILD",
    "RECORD",
    "REFERENCE",
    "REFERENCES",
    "REFRESH",
    "REGEX",
    "REJECT",
    "RELATE",
    "RELATION",
    "REMOVE",
    "REPLACE",
    "RETRY",
    "RETURN",
    "REVOKE",
    "REVOKED",
    "ROLES",
    "ROOT",
    "ROWS",
    "SC",
    "SCHEMAFUL",
    "SCHEMAFULL",
    "SCHEMALESS",
    "SECURITY",
    "SEGMENT",
    "SELECT",
    "SEQUENCE",
    "SESSION",
    "SET",
    "SHOW",
    "SIGNATURES",
    "SIGNER",
    "SIGNIN",
    "SIGNUP",
    "SILO",
    "SINCE",
    "SLEEP",
    "SNOWBALL",
    "SPATIAL",
    "SPLIT",
    "START",
    "STRICT",
    "STRING",
    "STRUCTURE",
    "SYSTEM",
    "TABLE",
    "TABLES",
    "TB",
    "TEMPFILES",
    "TERMS_CACHE",
    "TERMS_ORDER",
    "THEN",
    "THROW",
    "TIMEOUT",
    "TO",
    "TOKEN",
    "TOKENIZERS",
    "TRACE",
    "TRANSACTION",
    "TRUE",
    "TYPE",
    "ULID",
    "UNDECLARED",
    "UNIQUE",
    "UNSET",
    "UNSIGNED",
    "UPDATE",
    "UPPERCASE",
    "UPSERT",
    "URL",
    "USE",
    "USER",
    "USING",
    "UUID",
    "VALUE",
    "VALUES",
    "VERSION",
    "VS",
    "WHEN",
    "WHERE",
    "WITH",
];

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::{Decimal, Number, Table};

    fn name(name: &str) -> String {
        let mut writer = SqlWriter::new();
        writer.push_name(name);
        writer.finish().sql().to_string()
    }

    fn parameter(name: &str) -> String {
        let mut writer = SqlWriter::new();
        writer.push_parameter_name(name);
        writer.finish().sql().to_string()
    }

    #[test]
    fn values_are_numbered_from_zero_in_the_order_they_are_written() {
        let mut writer = SqlWriter::new();
        writer.push_str("SELECT * FROM person WHERE age > ");
        writer.push_value(18_i64);
        writer.push_str(" AND name = ");
        writer.push_value("tobie".to_string());
        writer.push_str(" AND active = ");
        writer.push_value(true);
        let query = writer.finish();

        assert_eq!(
            query.sql(),
            "SELECT * FROM person WHERE age > $qb_0 AND name = $qb_1 AND active = $qb_2"
        );
        let variables: Vec<(String, Value)> = query.variables().clone().into_iter().collect();
        assert_eq!(
            variables,
            vec![
                ("qb_0".to_string(), 18_i64.into_value()),
                ("qb_1".to_string(), "tobie".to_string().into_value()),
                ("qb_2".to_string(), true.into_value()),
            ]
        );
    }

    #[test]
    fn numbering_goes_past_nine_without_gaps() {
        let mut writer = SqlWriter::new();
        for number in 0..12_i64 {
            writer.push_value(number);
            writer.push_str(" ");
        }
        let query = writer.finish();
        assert!(query.sql().ends_with("$qb_9 $qb_10 $qb_11 "));
        assert_eq!(query.variables().len(), 12);
        assert_eq!(query.variables().get("qb_11"), Some(&11_i64.into_value()));
    }

    #[test]
    fn two_writers_fed_the_same_calls_give_the_same_query() {
        fn render() -> Query {
            let mut writer = SqlWriter::new();
            writer.push_str("UPDATE ");
            writer.push_name("user-archive");
            writer.push_str(" SET ");
            writer.push_name("value");
            writer.push_str(" = ");
            writer.push_value(1_i64);
            writer.push_str(" WHERE x = ");
            writer.push_parameter_name("zeta");
            writer.push_str(" OR y = ");
            writer.push_parameter_name("alpha");
            writer.bind("zeta", 2_i64).unwrap();
            writer.bind("alpha", 3_i64).unwrap();
            writer.push_value("b".to_string());
            writer.finish()
        }

        let first = render();
        assert_eq!(first, render());
        assert_eq!(
            first.sql(),
            "UPDATE `user-archive` SET `value` = $qb_0 WHERE x = $zeta OR y = $alpha$qb_1"
        );
        let names: Vec<&String> = first.variables().iter().map(|(name, _)| name).collect();
        assert_eq!(names, ["alpha", "qb_0", "qb_1", "zeta"]);
    }

    #[test]
    fn an_empty_writer_finishes_as_an_empty_query() {
        let query = SqlWriter::new().finish();
        assert_eq!(query.sql(), "");
        assert!(query.variables().is_empty());
    }

    #[test]
    fn bind_adds_the_variable_without_writing_text_or_using_a_number() {
        let mut writer = SqlWriter::new();
        writer.push_str("age > $min AND name = ");
        writer.bind("min", 18_i64).unwrap();
        writer.push_value("tobie".to_string());
        let query = writer.finish();

        assert_eq!(query.sql(), "age > $min AND name = $qb_0");
        assert_eq!(query.variables().get("min"), Some(&18_i64.into_value()));
        assert_eq!(query.variables().len(), 2);
    }

    #[test]
    fn a_name_bound_twice_with_the_same_value_is_bound_once() {
        let mut writer = SqlWriter::new();
        writer.bind("min", 18_i64).unwrap();
        writer.bind("min", 18_i64).unwrap();
        let query = writer.finish();
        assert_eq!(query.variables().len(), 1);
        assert_eq!(query.variables().get("min"), Some(&18_i64.into_value()));
    }

    #[test]
    fn a_name_bound_to_two_different_values_is_a_conflicting_binding() {
        let mut writer = SqlWriter::new();
        writer.bind("min", 18_i64).unwrap();
        let error = writer.bind("min", 21_i64).unwrap_err();
        assert_eq!(
            error,
            QueryError::ConflictingBinding {
                name: "min".to_string()
            }
        );
        assert_eq!(
            error.to_string(),
            "variable `min` is bound to two different values"
        );
        assert_eq!(
            writer.finish().variables().get("min"),
            Some(&18_i64.into_value())
        );
    }

    #[test]
    fn values_of_different_types_under_one_name_conflict() {
        let mut writer = SqlWriter::new();
        writer.bind("x", "1".to_string()).unwrap();
        assert!(matches!(
            writer.bind("x", 1_i64),
            Err(QueryError::ConflictingBinding { name }) if name == "x"
        ));
    }

    #[test]
    fn numbers_of_different_types_or_signs_under_one_name_conflict() {
        let cases: [(Value, Value); 6] = [
            (1_i64.into_value(), 1.0_f64.into_value()),
            (1.0_f64.into_value(), 1_i64.into_value()),
            (
                1_i64.into_value(),
                Value::Number(Number::Decimal(Decimal::new(1, 0))),
            ),
            (
                1.0_f64.into_value(),
                Value::Number(Number::Decimal(Decimal::new(1, 0))),
            ),
            (0.0_f64.into_value(), (-0.0_f64).into_value()),
            (vec![1_i64].into_value(), vec![1.0_f64].into_value()),
        ];
        for (first, second) in cases {
            let mut writer = SqlWriter::new();
            writer.bind("x", first.clone()).unwrap();
            assert!(
                matches!(
                    writer.bind("x", second.clone()),
                    Err(QueryError::ConflictingBinding { ref name }) if name == "x"
                ),
                "{first:?} then {second:?}"
            );
            assert_eq!(writer.finish().variables().get("x"), Some(&first));
        }
    }

    #[test]
    fn the_same_number_of_the_same_type_under_one_name_is_bound_once() {
        let mut writer = SqlWriter::new();
        writer.bind("x", 1.5_f64).unwrap();
        writer.bind("x", 1.5_f64).unwrap();
        writer.bind("y", vec![1_i64, 2]).unwrap();
        writer.bind("y", vec![1_i64, 2]).unwrap();
        assert_eq!(writer.finish().variables().iter().count(), 2);
    }

    #[test]
    fn a_bind_name_with_the_generated_prefix_is_reserved() {
        for reserved in ["qb_", "qb_0", "qb_x"] {
            let mut writer = SqlWriter::new();
            let error = writer.bind(reserved, 1_i64).unwrap_err();
            assert_eq!(
                error,
                QueryError::ReservedPrefix {
                    name: reserved.to_string(),
                    prefix: "qb_".to_string(),
                }
            );
            assert!(writer.finish().variables().is_empty());
        }
        let mut writer = SqlWriter::new();
        writer.bind("QB_x", 1_i64).unwrap();
        writer.bind("qbx", 1_i64).unwrap();
        writer.bind("qb", 1_i64).unwrap();
        assert_eq!(writer.finish().variables().len(), 3);
    }

    #[test]
    fn a_bind_name_that_is_not_an_identifier_is_invalid() {
        for invalid in ["", "a b", "1a", "a-b", "naïve", "$a", "a.b", "qb_a b"] {
            let mut writer = SqlWriter::new();
            let error = writer.bind(invalid, 1_i64).unwrap_err();
            assert_eq!(
                error,
                QueryError::InvalidBindName {
                    name: invalid.to_string()
                }
            );
            assert!(writer.finish().variables().is_empty());
        }
    }

    #[test]
    fn a_bind_name_may_be_a_keyword_or_start_with_an_underscore() {
        let mut writer = SqlWriter::new();
        for valid in ["value", "SELECT", "_", "_1", "a1_B"] {
            writer.bind(valid, 1_i64).unwrap();
        }
        assert_eq!(writer.finish().variables().len(), 5);
    }

    fn writer(options: BuildOptions) -> SqlWriter {
        SqlWriter::from_options(options).unwrap()
    }

    #[test]
    fn a_prefix_names_the_generated_variables() {
        let mut writer = writer(BuildOptions::new().prefix("adult"));
        writer.push_value(1_i64);
        writer.push_str(" ");
        writer.push_value(2_i64);
        let query = writer.finish();
        assert_eq!(query.sql(), "$adult_0 $adult_1");
        let names: Vec<&String> = query.variables().iter().map(|(name, _)| name).collect();
        assert_eq!(names, ["adult_0", "adult_1"]);
    }

    #[test]
    fn an_invalid_prefix_gives_no_writer() {
        assert!(matches!(
            SqlWriter::from_options(BuildOptions::new().prefix("1a")),
            Err(QueryError::InvalidPrefix { prefix }) if prefix == "1a"
        ));
    }

    #[test]
    fn names_with_qb_or_the_set_prefix_are_reserved() {
        let writer = writer(BuildOptions::new().prefix("adult"));
        for (name, prefix) in [("adult_", "adult_"), ("adult_x", "adult_"), ("qb_x", "qb_")] {
            assert_eq!(
                writer.check_reserved_prefix(name).unwrap_err(),
                QueryError::ReservedPrefix {
                    name: name.to_string(),
                    prefix: prefix.to_string(),
                }
            );
        }
        for name in ["adult", "adultx", "Adult_x", "x_adult_", "qb"] {
            writer.check_reserved_prefix(name).unwrap();
        }
        let default = writer_default();
        default.check_reserved_prefix("adult_x").unwrap();
        assert!(default.check_reserved_prefix("qb_0").is_err());
    }

    fn writer_default() -> SqlWriter {
        writer(BuildOptions::new())
    }

    #[test]
    fn a_raw_bind_name_with_the_set_prefix_is_reserved() {
        let mut writer = writer(BuildOptions::new().prefix("adult"));
        assert!(matches!(
            writer.bind("adult_x", 1_i64),
            Err(QueryError::ReservedPrefix { prefix, .. }) if prefix == "adult_"
        ));
        writer.bind("x", 1_i64).unwrap();
    }

    #[test]
    fn inlined_values_are_written_as_their_sql_text_without_variables() {
        let mut writer = writer(BuildOptions::new().inline_trusted_values());
        writer.push_value(18_i64);
        writer.push_str(" ");
        writer.push_value("it's".to_string());
        writer.push_str(" ");
        writer.push_value(vec![1_i64, 2]);
        writer.bind("k", 1_i64).unwrap();
        let query = writer.finish();
        assert_eq!(query.sql(), "18 \"it's\" [1, 2]");
        let names: Vec<&String> = query.variables().iter().map(|(name, _)| name).collect();
        assert_eq!(names, ["k"]);
    }

    #[test]
    fn an_inlined_table_is_written_through_type_table_at_any_depth() {
        let mut object = Object::new();
        object.insert("t", Table::from("person"));
        object.insert("odd key", 1_i64);
        object.insert("value", vec![Table::from("a`b")]);
        let cases: [(Value, &str); 4] = [
            (Table::from("person").into_value(), "type::table('person')"),
            (Table::from("it's").into_value(), "type::table(\"it's\")"),
            (
                Value::Array(vec![Table::from("person").into_value(), 1_i64.into_value()].into()),
                "[type::table('person'), 1]",
            ),
            (
                Value::Object(object),
                "{ 'odd key': 1, t: type::table('person'), value: [type::table('a`b')] }",
            ),
        ];
        for (value, expected) in cases {
            let mut writer = writer(BuildOptions::new().inline_trusted_values());
            writer.push_value(value);
            assert_eq!(writer.finish().sql(), expected);
        }
    }

    fn inlined(value: Value) -> String {
        let mut writer = writer(BuildOptions::new().inline_trusted_values());
        writer.push_value(value);
        writer.finish().sql().to_string()
    }

    #[test]
    fn an_inlined_record_id_quotes_a_keyword_table_and_a_nan_or_infinity_key() {
        let cases = [
            (RecordId::new("person", "x"), "person:x"),
            (RecordId::new("select", "x"), "`select`:x"),
            (RecordId::new("none", "x"), "`none`:x"),
            (RecordId::new("true", "x"), "`true`:x"),
            (RecordId::new("NaN", "x"), "`NaN`:x"),
            (RecordId::new("person", "NaN"), "person:`NaN`"),
            (RecordId::new("person", "Infinity"), "person:`Infinity`"),
            (RecordId::new("person", "true"), "person:true"),
            (RecordId::new("person", "a b"), "person:`a b`"),
            (RecordId::new("person", -5_i64), "person:-5"),
        ];
        for (record_id, expected) in cases {
            assert_eq!(inlined(record_id.into_value()), expected);
        }
    }

    #[test]
    fn an_inlined_record_id_key_is_walked_like_a_value() {
        let mut object = Object::new();
        object.insert("NaN", 1_i64);
        let array: Array = vec![
            Table::from("person").into_value(),
            RecordId::new("select", "x").into_value(),
        ]
        .into();
        assert_eq!(
            inlined(RecordId::new("t", array).into_value()),
            "t:[type::table('person'), `select`:x]"
        );
        assert_eq!(
            inlined(RecordId::new("t", object).into_value()),
            "t:{ 'NaN': 1 }"
        );
    }

    #[test]
    fn inlined_object_keys_quote_nan_and_infinity() {
        let mut object = Object::new();
        object.insert("NaN", 1_i64);
        object.insert("Infinity", 2_i64);
        object.insert("select", 3_i64);
        assert_eq!(
            inlined(Value::Object(object)),
            "{ 'Infinity': 2, 'NaN': 1, select: 3 }"
        );
        assert_eq!(inlined(Value::Object(Object::new())), "{}");
    }

    #[test]
    fn a_let_name_renders_as_a_parameter() {
        let mut writer = SqlWriter::new();
        writer.push_variable_name("limit", "let").unwrap();
        writer.push_str(" ");
        writer.push_variable_name("odd name", "let").unwrap();
        assert_eq!(writer.finish().sql(), "$limit $`odd name`");
    }

    #[test]
    fn binding_a_name_a_let_set_earlier_is_a_let_shadows_binding() {
        let mut writer = SqlWriter::new();
        writer.push_variable_name("x", "let").unwrap();
        assert_eq!(
            writer.bind("x", 1_i64).unwrap_err(),
            QueryError::LetShadowsBinding {
                name: "x".to_string()
            }
        );
        writer.bind("y", 1_i64).unwrap();
        assert!(writer.finish().variables().get("x").is_none());
    }

    #[test]
    fn a_let_of_a_name_bound_earlier_is_a_let_shadows_binding() {
        let mut writer = SqlWriter::new();
        writer.bind("x", 1_i64).unwrap();
        assert_eq!(
            writer.push_variable_name("x", "let").unwrap_err(),
            QueryError::LetShadowsBinding {
                name: "x".to_string()
            }
        );
        writer.push_variable_name("y", "let").unwrap();
        writer.push_variable_name("y", "let").unwrap();
    }

    #[test]
    fn a_for_name_that_is_empty_fails_naming_for() {
        assert_eq!(
            SqlWriter::new().push_variable_name("", "for").unwrap_err(),
            QueryError::EmptyName {
                kind: "variable name",
                input: String::new(),
                clause: "for",
            }
        );
    }

    #[test]
    fn a_for_name_with_qb_or_the_set_prefix_is_reserved() {
        assert_eq!(
            SqlWriter::new()
                .push_variable_name("qb_x", "for")
                .unwrap_err(),
            QueryError::ReservedPrefix {
                name: "qb_x".to_string(),
                prefix: "qb_".to_string(),
            }
        );
        let mut prefixed = writer(BuildOptions::new().prefix("adult"));
        assert_eq!(
            prefixed.push_variable_name("adult_x", "for").unwrap_err(),
            QueryError::ReservedPrefix {
                name: "adult_x".to_string(),
                prefix: "adult_".to_string(),
            }
        );
        assert_eq!(
            prefixed.push_variable_name("qb_x", "for").unwrap_err(),
            QueryError::ReservedPrefix {
                name: "qb_x".to_string(),
                prefix: "qb_".to_string(),
            }
        );
        prefixed.push_variable_name("adultx", "for").unwrap();
    }

    #[test]
    fn each_protected_for_name_fails_naming_the_variable() {
        for name in PROTECTED_NAMES {
            assert_eq!(
                SqlWriter::new()
                    .push_variable_name(name, "for")
                    .unwrap_err(),
                QueryError::ProtectedVariable {
                    name: name.to_string()
                }
            );
        }
    }

    #[test]
    fn a_for_name_a_raw_fragment_binds_is_a_let_shadows_binding() {
        let mut writer = SqlWriter::new();
        writer.bind("item", 1_i64).unwrap();
        assert_eq!(
            writer.push_variable_name("item", "for").unwrap_err(),
            QueryError::LetShadowsBinding {
                name: "item".to_string()
            }
        );
        writer.push_variable_name("other", "for").unwrap();
        assert_eq!(
            writer.bind("other", 1_i64).unwrap_err(),
            QueryError::LetShadowsBinding {
                name: "other".to_string()
            }
        );
        assert_eq!(writer.finish().sql(), "$other");
    }

    #[test]
    fn escape_name_quotes_as_the_builders_write_names() {
        for (input, expected) in [
            ("person", "person"),
            ("user-archive", "`user-archive`"),
            ("value", "`value`"),
            ("a`b", "`a\\`b`"),
            ("a\\b", "`a\\\\b`"),
            ("", "``"),
        ] {
            assert_eq!(escape_name(input), expected, "name {input:?}");
            assert_eq!(name(input), expected, "name {input:?}");
        }
    }

    #[test]
    fn plain_names_render_bare() {
        for plain in [
            "person", "_private", "a1", "first_name", "Person", "nan", "infinity", "NAN", "x",
        ] {
            assert_eq!(name(plain), plain);
        }
    }

    #[test]
    fn keywords_render_in_backticks_in_any_case() {
        for (keyword, expected) in [
            ("value", "`value`"),
            ("select", "`select`"),
            ("SELECT", "`SELECT`"),
            ("SeLeCt", "`SeLeCt`"),
            ("from", "`from`"),
            ("none", "`none`"),
            ("extend_candidates", "`extend_candidates`"),
            ("bm25", "`bm25`"),
            ("asc", "`asc`"),
            ("ns", "`ns`"),
        ] {
            assert_eq!(name(keyword), expected);
        }
    }

    #[test]
    fn nan_and_infinity_spelled_exactly_render_in_backticks() {
        assert_eq!(name("NaN"), "`NaN`");
        assert_eq!(name("Infinity"), "`Infinity`");
    }

    #[test]
    fn names_with_other_characters_render_in_backticks_with_escapes() {
        for (odd, expected) in [
            ("user-archive", "`user-archive`"),
            ("first name", "`first name`"),
            ("1abc", "`1abc`"),
            ("naïve", "`naïve`"),
            ("名前", "`名前`"),
            ("a`b", "`a\\`b`"),
            ("a\\b", "`a\\\\b`"),
            ("\\`", "`\\\\\\``"),
            ("person:tobie", "`person:tobie`"),
            ("a.b", "`a.b`"),
            ("", "``"),
        ] {
            assert_eq!(name(odd), expected, "name {odd:?}");
        }
    }

    #[test]
    fn parameter_names_that_are_identifiers_render_bare_even_as_keywords() {
        for (parameter_name, expected) in [
            ("limit", "$limit"),
            ("value", "$value"),
            ("SELECT", "$SELECT"),
            ("NaN", "$NaN"),
            ("_x1", "$_x1"),
        ] {
            assert_eq!(parameter(parameter_name), expected);
        }
    }

    #[test]
    fn other_parameter_names_render_in_backticks_with_escapes() {
        for (parameter_name, expected) in [
            ("odd name", "$`odd name`"),
            ("1a", "$`1a`"),
            ("a-b", "$`a-b`"),
            ("naïve", "$`naïve`"),
            ("a`b", "$`a\\`b`"),
            ("a\\b", "$`a\\\\b`"),
        ] {
            assert_eq!(parameter(parameter_name), expected);
        }
    }

    #[test]
    fn the_keyword_list_is_sorted_unique_and_upper_case() {
        assert!(KEYWORDS.windows(2).all(|pair| pair[0] < pair[1]));
        assert!(KEYWORDS.iter().all(|keyword| {
            !keyword.is_empty()
                && keyword
                    .bytes()
                    .all(|byte| byte.is_ascii_uppercase() || byte.is_ascii_digit() || byte == b'_')
        }));
        // 288 keywords and 10 other spellings in kw.rs.
        assert_eq!(KEYWORDS.len(), 298);
    }

    #[test]
    fn keyword_lookup_ignores_case_and_rejects_near_misses() {
        assert!(is_keyword("value"));
        assert!(is_keyword("Where"));
        assert!(is_keyword("SCHEMAFUL"));
        assert!(!is_keyword("selects"));
        assert!(!is_keyword("selec"));
        assert!(!is_keyword("person"));
        assert!(!is_keyword(""));
    }
}
