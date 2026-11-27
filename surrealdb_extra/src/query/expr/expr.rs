use std::fmt;

use super::{Field, IntoExpr};
use crate::query::QueryError;
use crate::query::query::Redacted;
use crate::query::sql_writer::{SqlWriter, is_identifier};
use crate::types::{SurrealValue, Table, ToSql, Value};

/// A SurrealQL expression: a field, a value, a parameter, a function call,
/// or a path on one of these.
///
/// | Expression | SurrealQL |
/// |---|---|
/// | `Expr::field("orders.total")` | `orders.total` |
/// | `Expr::value(18)` | `$qb_0`, with `qb_0` bound to `18` |
/// | `Expr::inline(18)` | `18` |
/// | `Expr::param("user").part("id")` | `$user.id` |
/// | `Expr::none()`, `Expr::null()` | `NONE`, `NULL` |
/// | `Expr::function("string::lowercase", [Expr::field("name")])` | `string::lowercase(name)` |
/// | `Expr::value(record).outgoing("likes")` | `$qb_0->likes` |
///
/// `NONE` and `NULL` are written as keywords, never bound: a value that
/// turns into [`Value::None`] or [`Value::Null`], such as `None::<String>`,
/// renders `NONE` or `NULL` too. `NONE` means the field is absent, `NULL` an
/// explicit empty value: a field set to `NULL` doesn't match `IS NONE`.
///
/// `Debug` prints the structure with each bound value as `<redacted>`; an
/// inlined value shows, since it is part of the SQL text.
///
/// ```
/// use surrealdb_extra::query::{Expr, Field};
///
/// let lowered = Expr::function("string::lowercase", [Expr::field("name")]);
/// let user_id = Expr::param("user").part("id");
/// let city: Expr = Field::new("address.city").into();
/// # let _ = (lowered, user_id, city);
/// ```
#[derive(Clone)]
pub struct Expr {
    node: Node,
}

#[derive(Clone)]
enum Node {
    Field(Field),
    Value(Value),
    Inline(Value),
    Param(String),
    None,
    Null,
    Function { name: String, args: Vec<Expr> },
    Path { base: Box<Expr>, path: Field },
}

impl Expr {
    /// A field path, rendered as [`Field`] renders it: `orders.total`.
    pub fn field(field: impl Into<Field>) -> Self {
        Self::from(field.into())
    }

    /// A value, bound as the next `$qb_<n>`. A value that turns into
    /// [`Value::None`] or [`Value::Null`] renders `NONE` or `NULL` instead.
    pub fn value(value: impl SurrealValue) -> Self {
        match value.into_value() {
            Value::None => Self::none(),
            Value::Null => Self::null(),
            value => Self::from_node(Node::Value(value)),
        }
    }

    /// A value written into the text through its [`ToSql`] form instead of
    /// being bound: `Expr::inline(18)` renders `18`, and a string is quoted
    /// and escaped.
    pub fn inline(value: impl SurrealValue) -> Self {
        match value.into_value() {
            Value::None => Self::none(),
            Value::Null => Self::null(),
            value => Self::from_node(Node::Inline(value)),
        }
    }

    /// An existing parameter: `$name`, or `` $`odd name` `` when the name
    /// isn't an identifier. A keyword stays bare: `$limit`.
    pub fn param(name: impl Into<String>) -> Self {
        Self::from_node(Node::Param(name.into()))
    }

    /// `NONE`: no value, the field is absent.
    pub fn none() -> Self {
        Self::from_node(Node::None)
    }

    /// `NULL`: an explicit empty value.
    pub fn null() -> Self {
        Self::from_node(Node::Null)
    }

    /// A function call: `name(arg, arg)`, or `name()` without arguments.
    ///
    /// The name is written as given and must match
    /// `[A-Za-z_][A-Za-z0-9_]*(::[A-Za-z_][A-Za-z0-9_]*)*`, such as `count`,
    /// `string::lowercase` or `fn::my_function`; any other name makes
    /// `build` fail with [`QueryError::InvalidFunctionName`]. Versioned
    /// `ml::` models need a raw fragment.
    pub fn function<I>(name: impl Into<String>, args: I) -> Self
    where
        I: IntoIterator,
        I::Item: IntoExpr,
    {
        Self::from_node(Node::Function {
            name: name.into(),
            args: args.into_iter().map(IntoExpr::into_expr).collect(),
        })
    }

    /// Reads the field `name` of the expression's value: `.name`, escaped
    /// like a field part.
    #[must_use]
    pub fn part(self, name: impl Into<String>) -> Self {
        self.with_path(|path| path.part(name))
    }

    /// Every value of the expression's value: `.*`.
    #[must_use]
    pub fn all(self) -> Self {
        self.with_path(Field::all)
    }

    /// The array element at `index`: `[index]`.
    #[must_use]
    pub fn index(self, index: i64) -> Self {
        self.with_path(|path| path.index(index))
    }

    /// An outgoing graph step to `table`: `->table`.
    #[must_use]
    pub fn outgoing(self, table: impl Into<Table>) -> Self {
        self.with_path(|path| path.outgoing(table))
    }

    /// An incoming graph step from `table`: `<-table`.
    #[must_use]
    pub fn incoming(self, table: impl Into<Table>) -> Self {
        self.with_path(|path| path.incoming(table))
    }

    /// A graph step to `table` in both directions: `<->table`.
    #[must_use]
    pub fn both(self, table: impl Into<Table>) -> Self {
        self.with_path(|path| path.both(table))
    }

    /// Writes the expression, or fails on an empty field name or an invalid
    /// function name. `clause` names where the expression was given, such
    /// as `where`.
    #[cfg_attr(
        not(test),
        expect(dead_code, reason = "the builders of later tickets render expressions")
    )]
    pub(crate) fn render(
        &self, writer: &mut SqlWriter, clause: &'static str,
    ) -> Result<(), QueryError> {
        match &self.node {
            Node::Field(field) => field.render(writer, clause)?,
            Node::Value(value) => writer.push_value(value.clone()),
            Node::Inline(value) => writer.push_str(&value.to_sql()),
            Node::Param(name) => writer.push_parameter_name(name),
            Node::None => writer.push_str("NONE"),
            Node::Null => writer.push_str("NULL"),
            Node::Function { name, args } => {
                if !name.split("::").all(is_identifier) {
                    return Err(QueryError::InvalidFunctionName { name: name.clone() });
                }
                writer.push_str(name);
                writer.push_str("(");
                for (position, arg) in args.iter().enumerate() {
                    if position > 0 {
                        writer.push_str(", ");
                    }
                    arg.render(writer, clause)?;
                }
                writer.push_str(")");
            }
            Node::Path { base, path } => {
                base.render(writer, clause)?;
                path.render_after_expression(writer, clause)?;
            }
        }
        Ok(())
    }

    fn from_node(node: Node) -> Self {
        Self { node }
    }

    /// Adds a path step: a field or path gets it directly, so
    /// `Expr::field("a").part("b")` is the field `a.b`.
    fn with_path(self, add_step: impl FnOnce(Field) -> Field) -> Self {
        let node = match self.node {
            Node::Field(field) => Node::Field(add_step(field)),
            Node::Path { base, path } => Node::Path {
                base,
                path: add_step(path),
            },
            node => Node::Path {
                base: Box::new(Self::from_node(node)),
                path: add_step(Field::graph()),
            },
        };
        Self::from_node(node)
    }
}

impl From<Field> for Expr {
    fn from(field: Field) -> Self {
        Self::from_node(Node::Field(field))
    }
}

impl fmt::Debug for Expr {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.debug_tuple("Expr").field(&self.node).finish()
    }
}

impl fmt::Debug for Node {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Field(field) => formatter.debug_tuple("Field").field(field).finish(),
            Self::Value(_) => formatter.debug_tuple("Value").field(&Redacted).finish(),
            Self::Inline(value) => formatter
                .debug_tuple("Inline")
                .field(&format_args!("{}", value.to_sql()))
                .finish(),
            Self::Param(name) => formatter.debug_tuple("Param").field(name).finish(),
            Self::None => formatter.write_str("None"),
            Self::Null => formatter.write_str("Null"),
            Self::Function { name, args } => formatter
                .debug_struct("Function")
                .field("name", name)
                .field("args", args)
                .finish(),
            Self::Path { base, path } => formatter
                .debug_struct("Path")
                .field("base", base)
                .field("path", path)
                .finish(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::query::Query;
    use crate::types::{RecordId, Variables};

    fn built(expr: &Expr) -> Result<Query, QueryError> {
        let mut writer = SqlWriter::new();
        expr.render(&mut writer, "where")?;
        Ok(writer.finish())
    }

    fn sql(expr: &Expr) -> String {
        built(expr).unwrap().sql().to_string()
    }

    fn assert_unbound(expr: &Expr, expected: &str) {
        let query = built(expr).unwrap();
        assert_eq!(query.sql(), expected, "{expr:?}");
        assert!(query.variables().is_empty(), "{expr:?}");
    }

    fn variables(values: Vec<(&str, Value)>) -> Variables {
        let mut variables = Variables::new();
        for (name, value) in values {
            variables.insert(name, value);
        }
        variables
    }

    #[test]
    fn a_field_renders_as_its_path() {
        assert_unbound(&Expr::field("orders.total"), "orders.total");
        assert_unbound(&Expr::field("value"), "`value`");
        assert_unbound(&Expr::field(Field::new("tags").index(0)), "tags[0]");
        assert_unbound(&Expr::field(String::from("a.b")), "a.b");
    }

    #[test]
    fn field_equals_a_converted_field() {
        let converted: Expr = Field::new("age").into();
        assert_eq!(sql(&converted), sql(&Expr::field("age")));
    }

    #[test]
    fn an_empty_field_fails_naming_the_clause() {
        let error = built(&Expr::field("")).unwrap_err();
        assert_eq!(error.to_string(), "empty field path in `where`");
    }

    #[test]
    fn a_value_is_bound_as_a_generated_variable() {
        let query = built(&Expr::value("tobie".to_string())).unwrap();
        assert_eq!(query.sql(), "$qb_0");
        assert_eq!(
            query.variables(),
            &variables(vec![("qb_0", "tobie".to_string().into_value())])
        );
    }

    #[test]
    fn function_values_are_numbered_in_the_order_of_the_text() {
        let query = built(&Expr::function(
            "f",
            [Expr::value(1_i64), Expr::value(2_i64)],
        ))
        .unwrap();
        assert_eq!(query.sql(), "f($qb_0, $qb_1)");
        assert_eq!(
            query.variables(),
            &variables(vec![
                ("qb_0", 1_i64.into_value()),
                ("qb_1", 2_i64.into_value()),
            ])
        );
    }

    #[test]
    fn nested_calls_number_values_in_the_order_of_the_text() {
        let expr = Expr::function(
            "outer",
            [
                Expr::value(1_i64),
                Expr::function("inner", [Expr::value(2_i64), Expr::field("x")]),
                Expr::value(3_i64),
            ],
        );
        let query = built(&expr).unwrap();
        assert_eq!(query.sql(), "outer($qb_0, inner($qb_1, x), $qb_2)");
        assert_eq!(query.variables().get("qb_2"), Some(&3_i64.into_value()));
    }

    #[test]
    fn inlined_values_render_as_their_sql_text() {
        assert_unbound(&Expr::inline(42_i64), "42");
        assert_unbound(&Expr::inline("tobie".to_string()), "'tobie'");
        assert_unbound(&Expr::inline(true), "true");
    }

    #[test]
    fn an_inlined_string_with_a_quote_backslash_and_newline_is_escaped() {
        assert_unbound(
            &Expr::inline("it's a \\ path\nnext".to_string()),
            r#""it's a \\ path\nnext""#,
        );
    }

    #[test]
    fn none_and_null_render_as_keywords_from_every_source() {
        for (expr, expected) in [
            (Expr::none(), "NONE"),
            (Expr::null(), "NULL"),
            (Expr::value(Value::None), "NONE"),
            (Expr::value(Value::Null), "NULL"),
            (Expr::value(None::<String>), "NONE"),
            (Expr::inline(Value::None), "NONE"),
            (Expr::inline(Value::Null), "NULL"),
            (Expr::inline(None::<i64>), "NONE"),
        ] {
            assert_unbound(&expr, expected);
        }
    }

    #[test]
    fn some_binds_the_inner_value() {
        let query = built(&Expr::value(Some(5_i64))).unwrap();
        assert_eq!(query.sql(), "$qb_0");
        assert_eq!(query.variables().get("qb_0"), Some(&5_i64.into_value()));
    }

    #[test]
    fn parameters_render_bare_or_backticked() {
        assert_unbound(&Expr::param("user"), "$user");
        assert_unbound(&Expr::param("limit"), "$limit");
        assert_unbound(&Expr::param("odd name"), "$`odd name`");
        assert_unbound(&Expr::param("user").part("id"), "$user.id");
    }

    #[test]
    fn path_methods_render_their_steps() {
        let user = || Expr::param("user");
        assert_unbound(&user().part("name"), "$user.name");
        assert_unbound(&user().all(), "$user.*");
        assert_unbound(&user().index(2), "$user[2]");
        assert_unbound(&user().index(-1), "$user[-1]");
        assert_unbound(&user().outgoing("likes"), "$user->likes");
        assert_unbound(&user().incoming("likes"), "$user<-likes");
        assert_unbound(&user().both("knows"), "$user<->knows");
        assert_unbound(
            &user().outgoing("likes").part("title").index(0).all(),
            "$user->likes.title[0].*",
        );
    }

    #[test]
    fn keyword_and_odd_path_names_are_backticked() {
        let user = || Expr::param("user");
        assert_unbound(&user().part("value"), "$user.`value`");
        assert_unbound(&user().part("first name"), "$user.`first name`");
        assert_unbound(&user().outgoing("select"), "$user->`select`");
        assert_unbound(&user().incoming("user-archive"), "$user<-`user-archive`");
        assert_unbound(&user().both("a`b"), "$user<->`a\\`b`");
    }

    #[test]
    fn a_path_on_a_bound_record_follows_its_variable() {
        let record = RecordId::new("person", "tobie");
        let query = built(&Expr::value(record.clone()).outgoing("likes")).unwrap();
        assert_eq!(query.sql(), "$qb_0->likes");
        assert_eq!(query.variables().get("qb_0"), Some(&record.into_value()));
    }

    #[test]
    fn a_path_on_a_field_extends_the_field() {
        assert_unbound(&Expr::field("a").part("b").index(1), "a.b[1]");
        assert_eq!(sql(&Expr::field("a").part("b")), sql(&Expr::field("a.b")));
    }

    #[test]
    fn paths_work_on_calls_inlined_values_and_keywords() {
        assert_unbound(
            &Expr::function("fn::user", Vec::<Expr>::new()).part("id"),
            "fn::user().id",
        );
        assert_unbound(&Expr::inline(42_i64).part("x"), "42.x");
        assert_unbound(&Expr::none().part("x"), "NONE.x");
    }

    #[test]
    fn an_empty_path_part_fails() {
        let error = built(&Expr::param("user").part("")).unwrap_err();
        assert_eq!(error.to_string(), "empty field part in `where`");
        let error = built(&Expr::param("user").outgoing("")).unwrap_err();
        assert_eq!(error.to_string(), "empty graph table in `where`");
        let error = built(&Expr::field("a").part("")).unwrap_err();
        assert_eq!(error.to_string(), "empty field part in `where`");
    }

    #[test]
    fn valid_function_names_render_as_given() {
        assert_unbound(&Expr::function("count", Vec::<Expr>::new()), "count()");
        assert_unbound(
            &Expr::function("string::lowercase", [Expr::field("name")]),
            "string::lowercase(name)",
        );
        assert_unbound(
            &Expr::function("fn::my_function", [Expr::field("a"), Expr::field("b")]),
            "fn::my_function(a, b)",
        );
        assert_unbound(
            &Expr::function("time::now", Vec::<Expr>::new()),
            "time::now()",
        );
        assert_unbound(
            &Expr::function("_a::B1::c_2", [Expr::none()]),
            "_a::B1::c_2(NONE)",
        );
    }

    #[test]
    fn invalid_function_names_fail_naming_the_function() {
        for name in [
            "", "string::", "a b", "::a", "a:::b", "a:b", "1a", "a::1b", "a-b", "ml::m<1.0.0>",
            "naïve",
        ] {
            let error = built(&Expr::function(name, Vec::<Expr>::new())).unwrap_err();
            assert_eq!(
                error,
                QueryError::InvalidFunctionName {
                    name: name.to_string()
                },
                "{name:?}"
            );
        }
        let message = built(&Expr::function("a b", Vec::<Expr>::new()))
            .unwrap_err()
            .to_string();
        assert!(message.contains("`a b`"), "{message}");
        let message = built(&Expr::function("", Vec::<Expr>::new()))
            .unwrap_err()
            .to_string();
        assert_eq!(message, "empty function name");
    }

    #[test]
    fn an_invalid_function_name_inside_an_argument_fails() {
        let expr = Expr::function("f", [Expr::function("bad name", Vec::<Expr>::new())]);
        assert!(matches!(
            built(&expr),
            Err(QueryError::InvalidFunctionName { name }) if name == "bad name"
        ));
    }

    #[test]
    fn function_arguments_take_values_fields_and_expressions() {
        let query = built(&Expr::function("f", ["vip"])).unwrap();
        assert_eq!(query.sql(), "f($qb_0)");
        assert_eq!(
            query.variables().get("qb_0"),
            Some(&"vip".to_string().into_value())
        );
        assert_unbound(
            &Expr::function("f", [Field::new("a"), Field::new("b")]),
            "f(a, b)",
        );
    }

    #[test]
    fn an_expr_is_send_sync_and_clone() {
        fn assert_traits<T: Send + Sync + Clone>() {}
        assert_traits::<Expr>();
        let expr = Expr::function("f", [Expr::value(1_i64)]).part("x");
        assert_eq!(sql(&expr.clone()), sql(&expr));
    }

    #[test]
    fn debug_redacts_bound_values_and_shows_inlined_ones() {
        let expr = Expr::function(
            "f",
            [
                Expr::value("hunter2-secret".to_string()),
                Expr::inline("shown-inline".to_string()),
                Expr::param("user").part("id"),
                Expr::none(),
            ],
        );
        let debug = format!("{expr:?}");
        assert!(debug.contains("<redacted>"), "{debug}");
        assert!(!debug.contains("hunter2"), "{debug}");
        assert!(debug.contains("'shown-inline'"), "{debug}");
        assert!(debug.contains("Param(\"user\")"), "{debug}");
        assert!(debug.starts_with("Expr(Function { name: \"f\""), "{debug}");
        let debug = format!(
            "{:?}",
            Expr::value(RecordId::new("person", "secret_id")).outgoing("likes")
        );
        assert!(!debug.contains("secret_id"), "{debug}");
        assert!(debug.contains("<redacted>"), "{debug}");
    }
}
