use std::collections::HashSet;
use std::fmt;
use std::ops::{Add, Div, Mul, Not, Sub};
use std::sync::Arc;

use super::operator::Operator;
use super::{Field, GraphStep, IntoExpr, Raw};
use crate::query::redacted::Redacted;
use crate::query::sql_writer::{SqlWriter, is_identifier, object_key};
use crate::query::statement::Sealed;
use crate::query::{BuildOptions, Query, QueryError, Statement};
use crate::types::{SurrealValue, ToSql, Value};

/// A SurrealQL expression: a field, a value, a parameter, a function call,
/// a path on one of these, or operators combining them.
///
/// | Expression | SurrealQL |
/// |---|---|
/// | `Expr::field("orders.total")` | `orders.total` |
/// | `Expr::value(18)` | `$qb_0`, with `qb_0` bound to `18` |
/// | `Expr::inline(18)` | `18` |
/// | `Expr::param("user").part("id")` | `$user.id` |
/// | `Expr::none()`, `Expr::null()` | `NONE`, `NULL` |
/// | `Expr::function("string::lowercase", [Expr::field("name")])` | `string::lowercase(name)` |
/// | `Expr::call("time::now")` | `time::now()` |
/// | `Expr::object([("a", 1)])` | `{ a: $qb_0 }` |
/// | `Expr::array([1, 2])` | `[$qb_0, $qb_1]` |
/// | `Expr::value(record).outgoing("likes")` | `$qb_0->likes` |
/// | `Expr::group(Expr::field("items").part("tags")).index(0)` | `(items.tags)[0]` |
/// | `Expr::param("list").method("slice", [1, 3])` | `$list.slice($qb_0, $qb_1)` |
/// | `Expr::field("tags").call_method("len")` | `tags.len()` |
/// | `Expr::field("age").gte(18).and(Expr::field("active"))` | `age >= $qb_0 AND active` |
/// | `Expr::field("price") * Expr::field("quantity") + 5` | `price * quantity + $qb_0` |
/// | `!Expr::field("active")` | `!active` |
/// | `Expr::field("nickname").nullish_or(Expr::field("name"))` | `nickname ?? name` |
///
/// Operators are methods (`eq`, `contains`, `and`, `nullish_or`...) and
/// the Rust operators `+`, `-`, `*`, `/` and `!`. The expression tree
/// decides the grouping, never the order of the calls: the text gets
/// parentheses where SurrealDB's precedence would read it differently, such
/// as `(a OR b) AND c`, and around a comparison inside another comparison,
/// `(a = b) = c`, which SurrealDB rejects bare. `??` and `?:` bind looser
/// than `OR`, and one inside the other is grouped: `(a ?? b) ?: c`.
/// SurrealQL has no `NOT` keyword: `!` renders `!active`, or `!(a AND b)`
/// for an operator expression. `1 + expr` can't be written in Rust; write
/// `Expr::value(1) + expr`.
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
/// let adult_vip = Expr::field("age")
///     .gte(18)
///     .and(Expr::field("tags").contains("vip"));
/// let total = Expr::field("price") * Expr::field("quantity") + 5;
/// let open = (!Expr::field("closed")).and(Expr::field("deleted_at").is_none());
/// # let _ = (lowered, user_id, city, adult_vip, total, open);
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
    Function {
        name: String,
        args: Vec<Expr>,
    },
    Path {
        base: Box<Expr>,
        path: Field,
    },
    Binary {
        operator: Operator,
        left: Box<Expr>,
        right: Box<Expr>,
    },
    Not(Box<Expr>),
    Raw(Raw),
    Subquery {
        statement: Arc<dyn NestedStatement>,
        /// An `IF`, whose `RETURN`s end more than the `IF` when it is used
        /// as a value.
        is_conditional: bool,
    },
    Object(Vec<(String, Expr)>),
    Array(Vec<Expr>),
    Group(Box<Expr>),
    Method {
        receiver: Box<Expr>,
        name: String,
        args: Vec<Expr>,
    },
}

/// A statement that can sit inside an expression. Shared, not copied, on
/// `clone`: a nested statement is never changed after it is built.
pub(crate) trait NestedStatement: Statement + fmt::Debug + Send + Sync {}

impl<T: Statement + fmt::Debug + Send + Sync> NestedStatement for T {}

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

    /// A value written into the text instead of being bound:
    /// `Expr::inline(18)` renders `18`, and a string is quoted and escaped.
    /// It is written as [`BuildOptions::inline_trusted_values`] writes
    /// values, so a table renders `type::table('person')`, alone or inside
    /// an array or object, and never reads as a field.
    pub fn inline(value: impl SurrealValue) -> Self {
        match value.into_value() {
            Value::None => Self::none(),
            Value::Null => Self::null(),
            value => Self::from_node(Node::Inline(value)),
        }
    }

    /// An existing parameter: `$name`, or `` $`odd name` `` when the name
    /// isn't an identifier. A keyword stays bare: `$limit`.
    ///
    /// An empty name makes `build` fail with [`QueryError::EmptyName`], and
    /// a name that starts with `qb_`, the prefix of the generated variables,
    /// or with the [`BuildOptions::prefix`] of the build, with
    /// [`QueryError::ReservedPrefix`].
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

    /// A function call without arguments: `name()`, the short form of
    /// [`Expr::function`]`(name, [])`. The name is checked as
    /// [`Expr::function`] checks it: an invalid one makes `build` fail with
    /// [`QueryError::InvalidFunctionName`].
    ///
    /// ```
    /// use surrealdb_extra::query::Expr;
    ///
    /// let fresh = Expr::field("expires_at").gt(Expr::call("time::now")).build()?;
    /// assert_eq!(fresh.sql(), "expires_at > time::now()");
    /// # Ok::<(), surrealdb_extra::query::QueryError>(())
    /// ```
    pub fn call(name: impl Into<String>) -> Self {
        Self::function(name, Vec::<Self>::new())
    }

    /// An object literal: `{ key: value, key: value }`, or `{}` without
    /// pairs. The values render as any expression, so plain values are
    /// bound as `$qb_<n>` in the order of the text.
    ///
    /// A key renders bare when it matches `[A-Za-z_][A-Za-z0-9_]*`, a
    /// keyword such as `value` or `select` too, and isn't exactly `NaN` or
    /// `Infinity`; any other key renders as a single-quoted string with `\`
    /// and `'` escaped: `{ 'a-b': 3, '': 4 }`. The same key twice makes
    /// `build` fail with [`QueryError::DuplicateKey`]. As a statement of
    /// its own the object renders bare: SurrealDB reads `{ a: 1 }` there as
    /// an object, not a block.
    ///
    /// ```
    /// use std::time::Duration;
    ///
    /// use surrealdb_extra::query::Expr;
    ///
    /// let content = Expr::object([
    ///     ("code_hash", Expr::function("crypto::sha256", [Expr::param("code")])),
    ///     ("expires_at", Expr::call("time::now") + Expr::inline(Duration::from_secs(600))),
    /// ])
    /// .build()?;
    /// assert_eq!(
    ///     content.sql(),
    ///     "{ code_hash: crypto::sha256($code), expires_at: time::now() + 10m }"
    /// );
    /// # Ok::<(), surrealdb_extra::query::QueryError>(())
    /// ```
    pub fn object<I, K, V>(pairs: I) -> Self
    where
        I: IntoIterator<Item = (K, V)>,
        K: Into<String>,
        V: IntoExpr,
    {
        Self::from_node(Node::Object(
            pairs
                .into_iter()
                .map(|(key, value)| (key.into(), value.into_expr()))
                .collect(),
        ))
    }

    /// An array literal: `[item, item]`, or `[]` without items. Plain
    /// values are bound as `$qb_<n>` in the order of the text.
    ///
    /// ```
    /// use surrealdb_extra::query::Expr;
    ///
    /// let list = Expr::array([Expr::value(1), Expr::field("n")]).build()?;
    /// assert_eq!(list.sql(), "[$qb_0, n]");
    /// # Ok::<(), surrealdb_extra::query::QueryError>(())
    /// ```
    pub fn array<I>(items: I) -> Self
    where
        I: IntoIterator,
        I::Item: IntoExpr,
    {
        Self::from_node(Node::Array(
            items.into_iter().map(IntoExpr::into_expr).collect(),
        ))
    }

    /// The value in parentheses, `(value)`, so that a following
    /// [`index`](Self::index), [`part`](Self::part), graph step or
    /// [`method`](Self::method) applies to the whole value, not to each
    /// element: `Expr::group(Expr::field("items").part("tags")).index(0)`
    /// renders `(items.tags)[0]`. A nested statement or another group
    /// already brings its parentheses, and gets no second pair.
    ///
    /// On SurrealDB 4.0 grouping changes the result in these cases:
    ///
    /// - After a field path over an array, an index, a `[WHERE ..]` filter,
    ///   a method or a graph step applies to each element. With
    ///   `$a = [{ b: [1, 2] }, { b: [3, 4] }]`, `$a.b[0]` is `[1, 3]` while
    ///   `($a.b)[0]` is `[1, 2]`, and `$a.b.len()` is `[2, 2]` while
    ///   `($a.b).len()` is `2`.
    /// - After a graph path and a field, an index or a method applies to
    ///   each element: `->likes->person.n[0]` gives one `NONE` per element,
    ///   `(->likes->person.n)[0]` the first `n`.
    /// - A graph step after a grouped graph path gives one array per
    ///   element, `(->likes->person)->likes->person`, where the bare path
    ///   gives one flat array.
    ///
    /// An index right after a graph path (`->likes->person[0]`), a field
    /// after a grouped graph path, and `.*` give the same result either
    /// way. The error of a value inside the group names the clause the
    /// group sits in.
    ///
    /// ```
    /// use surrealdb_extra::query::Expr;
    ///
    /// let first = Expr::group(Expr::field("items").part("tags")).index(0).build()?;
    /// assert_eq!(first.sql(), "(items.tags)[0]");
    /// let each = Expr::field("items").part("tags").index(0).build()?;
    /// assert_eq!(each.sql(), "items.tags[0]");
    /// # Ok::<(), surrealdb_extra::query::QueryError>(())
    /// ```
    pub fn group(value: impl IntoExpr) -> Self {
        let value = value.into_expr();
        match value.node {
            Node::Group(_) | Node::Subquery { .. } => value,
            node => Self::from_node(Node::Group(Box::new(Self::from_node(node)))),
        }
    }

    /// A method call on the expression's value: `receiver.name(arg, arg)`,
    /// such as `name.trim()` or `$list.slice(1, 3)`. The arguments
    /// render as any expression, plain values bound in the order of the
    /// text, after the receiver's.
    ///
    /// The name is written as a field part: bare when it is an identifier,
    /// in backticks when it is a keyword, `NaN`, `Infinity` or no
    /// identifier. Some method names are keywords and so render in
    /// backticks, such as `uppercase`, `lowercase`, `split`, `values` and
    /// `contains`: ``name.`uppercase`()``, which SurrealDB reads as
    /// `name.uppercase()`. An empty name makes `build`
    /// fail with [`QueryError::EmptyName`]. A receiver that is an operator
    /// expression, a [`Raw`] fragment, or a value written into the text as
    /// a range, an open record-id range or with a leading `-` (`-Infinity`)
    /// is put in parentheses.
    ///
    /// After a field path over an array the method applies to each element:
    /// `$a.b.len()` gives one length per element. Use
    /// [`Expr::group`] for the length of the whole path, `($a.b).len()`.
    ///
    /// ```
    /// use surrealdb_extra::query::Expr;
    ///
    /// let query = Expr::param("list").method("slice", [1, 3]).call_method("len").build()?;
    /// assert_eq!(query.sql(), "$list.slice($qb_0, $qb_1).len()");
    /// let query = (Expr::field("a") + Expr::field("b")).call_method("to_string").build()?;
    /// assert_eq!(query.sql(), "(a + b).to_string()");
    /// # Ok::<(), surrealdb_extra::query::QueryError>(())
    /// ```
    #[must_use]
    pub fn method<I>(self, name: impl Into<String>, args: I) -> Self
    where
        I: IntoIterator,
        I::Item: IntoExpr,
    {
        Self::from_node(Node::Method {
            receiver: Box::new(self),
            name: name.into(),
            args: args.into_iter().map(IntoExpr::into_expr).collect(),
        })
    }

    /// A method call without arguments: `receiver.name()`, the short form
    /// of [`method`](Self::method)`(name, [])`, written and checked as
    /// [`method`](Self::method) writes and checks it.
    ///
    /// ```
    /// use surrealdb_extra::query::Expr;
    ///
    /// let query = Expr::field("tags").call_method("len").build()?;
    /// assert_eq!(query.sql(), "tags.len()");
    /// # Ok::<(), surrealdb_extra::query::QueryError>(())
    /// ```
    #[must_use]
    pub fn call_method(self, name: impl Into<String>) -> Self {
        self.method(name, Vec::<Self>::new())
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

    /// An outgoing graph step: `->likes`, or `->(likes WHERE ..)` for a
    /// filtered [`GraphStep`].
    #[must_use]
    pub fn outgoing(self, step: impl Into<GraphStep>) -> Self {
        self.with_path(|path| path.outgoing(step))
    }

    /// An incoming graph step: `<-likes`, or `<-(likes WHERE ..)` for a
    /// filtered [`GraphStep`].
    #[must_use]
    pub fn incoming(self, step: impl Into<GraphStep>) -> Self {
        self.with_path(|path| path.incoming(step))
    }

    /// A graph step in both directions: `<->likes`, or
    /// `<->(likes WHERE ..)` for a filtered [`GraphStep`].
    #[must_use]
    pub fn both(self, step: impl Into<GraphStep>) -> Self {
        self.with_path(|path| path.both(step))
    }

    /// `self = other`.
    #[must_use]
    pub fn eq(self, other: impl IntoExpr) -> Self {
        self.binary(Operator::Eq, other)
    }

    /// `self != other`.
    #[must_use]
    pub fn ne(self, other: impl IntoExpr) -> Self {
        self.binary(Operator::Ne, other)
    }

    /// `self < other`.
    #[must_use]
    pub fn lt(self, other: impl IntoExpr) -> Self {
        self.binary(Operator::Lt, other)
    }

    /// `self <= other`.
    #[must_use]
    pub fn lte(self, other: impl IntoExpr) -> Self {
        self.binary(Operator::Lte, other)
    }

    /// `self > other`.
    #[must_use]
    pub fn gt(self, other: impl IntoExpr) -> Self {
        self.binary(Operator::Gt, other)
    }

    /// `self >= other`.
    #[must_use]
    pub fn gte(self, other: impl IntoExpr) -> Self {
        self.binary(Operator::Gte, other)
    }

    /// `self IN other`: the value is in the array `other`.
    #[must_use]
    pub fn is_in(self, other: impl IntoExpr) -> Self {
        self.binary(Operator::In, other)
    }

    /// `self NOT IN other`: the value is not in the array `other`.
    #[must_use]
    pub fn not_in(self, other: impl IntoExpr) -> Self {
        self.binary(Operator::NotIn, other)
    }

    /// `self ALLINSIDE other`: every element of `self` is in `other`.
    #[must_use]
    pub fn all_inside(self, other: impl IntoExpr) -> Self {
        self.binary(Operator::AllInside, other)
    }

    /// `self ANYINSIDE other`: some element of `self` is in `other`.
    #[must_use]
    pub fn any_inside(self, other: impl IntoExpr) -> Self {
        self.binary(Operator::AnyInside, other)
    }

    /// `self NONEINSIDE other`: no element of `self` is in `other`.
    #[must_use]
    pub fn none_inside(self, other: impl IntoExpr) -> Self {
        self.binary(Operator::NoneInside, other)
    }

    /// `self CONTAINS other`: `self` holds the value `other`.
    #[must_use]
    pub fn contains(self, other: impl IntoExpr) -> Self {
        self.binary(Operator::Contains, other)
    }

    /// `self CONTAINSNOT other`: `self` doesn't hold the value `other`.
    #[must_use]
    pub fn contains_not(self, other: impl IntoExpr) -> Self {
        self.binary(Operator::ContainsNot, other)
    }

    /// `self CONTAINSALL other`: `self` holds every element of `other`.
    #[must_use]
    pub fn contains_all(self, other: impl IntoExpr) -> Self {
        self.binary(Operator::ContainsAll, other)
    }

    /// `self CONTAINSANY other`: `self` holds some element of `other`.
    #[must_use]
    pub fn contains_any(self, other: impl IntoExpr) -> Self {
        self.binary(Operator::ContainsAny, other)
    }

    /// `self CONTAINSNONE other`: `self` holds no element of `other`.
    #[must_use]
    pub fn contains_none(self, other: impl IntoExpr) -> Self {
        self.binary(Operator::ContainsNone, other)
    }

    /// `self @@ other`: a full-text match, which needs a full-text index on
    /// the field.
    #[must_use]
    pub fn matches(self, other: impl IntoExpr) -> Self {
        self.binary(Operator::Matches, other)
    }

    /// `self AND other`.
    #[must_use]
    pub fn and(self, other: impl IntoExpr) -> Self {
        self.binary(Operator::And, other)
    }

    /// `self OR other`.
    #[must_use]
    pub fn or(self, other: impl IntoExpr) -> Self {
        self.binary(Operator::Or, other)
    }

    /// `self ?? other`: `self`, or `other` when `self` is `NONE` or `NULL`.
    ///
    /// It binds looser than every other operator, `OR` too: `a OR b ?? c`
    /// means `(a OR b) ?? c`. A chain renders flat, `a ?? b ?? c`; a mix
    /// with `?:` is grouped, `(a ?? b) ?: c`.
    ///
    /// ```
    /// use surrealdb_extra::query::Expr;
    ///
    /// let secret = Expr::field("recovery_key_secret").nullish_or(1).build()?;
    /// assert_eq!(secret.sql(), "recovery_key_secret ?? $qb_0");
    /// let grouped = Expr::field("a").nullish_or(Expr::field("b")).eq(1).build()?;
    /// assert_eq!(grouped.sql(), "(a ?? b) = $qb_0");
    /// # Ok::<(), surrealdb_extra::query::QueryError>(())
    /// ```
    #[must_use]
    pub fn nullish_or(self, other: impl IntoExpr) -> Self {
        self.binary(Operator::NullishOr, other)
    }

    /// `self ?: other`: `self`, or `other` when `self` is falsy: `NONE`,
    /// `NULL`, `false`, `0`, `''`, `[]` or `{}`.
    ///
    /// It binds as [`nullish_or`](Self::nullish_or) does, looser than `OR`:
    /// a chain renders flat, `a ?: b ?: c`, and a mix with `??` is grouped.
    ///
    /// ```
    /// use surrealdb_extra::query::Expr;
    ///
    /// let name = Expr::field("nickname")
    ///     .truthy_or(Expr::field("name"))
    ///     .truthy_or("anonymous")
    ///     .build()?;
    /// assert_eq!(name.sql(), "nickname ?: name ?: $qb_0");
    /// # Ok::<(), surrealdb_extra::query::QueryError>(())
    /// ```
    #[must_use]
    pub fn truthy_or(self, other: impl IntoExpr) -> Self {
        self.binary(Operator::TruthyOr, other)
    }

    /// `self IS NONE`: the value is absent.
    #[must_use]
    pub fn is_none(self) -> Self {
        self.binary(Operator::Is, Self::none())
    }

    /// `self IS NULL`: the value is `NULL`, which an absent value isn't.
    #[must_use]
    pub fn is_null(self) -> Self {
        self.binary(Operator::Is, Self::null())
    }

    /// `self IS NOT NONE`: the value is present.
    #[must_use]
    pub fn is_not_none(self) -> Self {
        self.binary(Operator::IsNot, Self::none())
    }

    /// `self IS NOT NULL`: the value isn't `NULL`.
    #[must_use]
    pub fn is_not_null(self) -> Self {
        self.binary(Operator::IsNot, Self::null())
    }

    /// A [`Select`](crate::query::Select), [`Create`](crate::query::Create),
    /// [`Update`](crate::query::Update) or [`Delete`](crate::query::Delete)
    /// as an expression, for where a plain `Expr` is needed. Anywhere that
    /// takes `impl IntoExpr` takes the builder itself.
    ///
    /// The builder renders in parentheses and shares the outer query's
    /// variables: its values number on from the outer ones, in the order of
    /// the text. Its build error is the outer query's build error. An `Expr`
    /// or a [`Raw`] given here stays as it is.
    ///
    /// ```
    /// use surrealdb_extra::query::{Expr, Select};
    ///
    /// let names = Expr::subquery(Select::value(Expr::field("name")).from("person"));
    /// let query = Select::value(Expr::function("count", [names]))
    ///     .from_only(Expr::param("place"))
    ///     .build()?;
    /// assert_eq!(
    ///     query.sql(),
    ///     "SELECT VALUE count((SELECT VALUE name FROM person)) FROM ONLY $place"
    /// );
    /// # Ok::<(), surrealdb_extra::query::QueryError>(())
    /// ```
    pub fn subquery(builder: impl Statement + IntoExpr) -> Self {
        builder.into_expr()
    }

    /// The expression as a value on its own, such as a condition to put in
    /// a hand-written query: `age >= $qb_0`. A leading `$name =` gets no
    /// parentheses, as it would as a statement.
    ///
    /// # Errors
    ///
    /// Fails with the [`QueryError`] of the first input that is wrong: an
    /// empty field or parameter name, an invalid function name, or a raw
    /// binding that clashes.
    pub fn build(self) -> Result<Query, QueryError> {
        self.build_with(BuildOptions::new())
    }

    /// [`build`](Self::build) with [`BuildOptions`]: a prefix for the
    /// generated variables, or values written into the text.
    ///
    /// ```
    /// use surrealdb_extra::query::{BuildOptions, Expr};
    ///
    /// let fragment = Expr::field("age")
    ///     .gte(18)
    ///     .build_with(BuildOptions::new().prefix("adult"))?;
    /// assert_eq!(fragment.sql(), "age >= $adult_0");
    /// # Ok::<(), surrealdb_extra::query::QueryError>(())
    /// ```
    ///
    /// # Errors
    ///
    /// Fails as [`build`](Self::build) does, and with
    /// [`QueryError::InvalidPrefix`] for an invalid prefix.
    pub fn build_with(self, options: BuildOptions) -> Result<Query, QueryError> {
        let mut writer = SqlWriter::from_options(options)?;
        writer.mark_whole_value();
        self.render(&mut writer, "expression")?;
        Ok(writer.finish())
    }

    /// A nested statement, rendered in parentheses on the same writer, so
    /// its values number on from the outer query's.
    pub(crate) fn from_statement(
        statement: impl Statement + fmt::Debug + Send + Sync + 'static,
    ) -> Self {
        Self::from_node(Node::Subquery {
            statement: Arc::new(statement),
            is_conditional: false,
        })
    }

    /// An `IF` statement nested as a value, which
    /// [`render`](Self::render) tracks for the `RETURN`s inside it.
    pub(crate) fn from_conditional_statement(
        statement: impl Statement + fmt::Debug + Send + Sync + 'static,
    ) -> Self {
        Self::from_node(Node::Subquery {
            statement: Arc::new(statement),
            is_conditional: true,
        })
    }

    /// Writes the expression, or fails on an empty field name or an invalid
    /// function name. `clause` names where the expression was given, such
    /// as `where`.
    pub(crate) fn render(
        &self, writer: &mut SqlWriter, clause: &'static str,
    ) -> Result<(), QueryError> {
        let whole_value = writer.take_whole_value();
        match &self.node {
            Node::Field(field) => field.render(writer, clause)?,
            Node::Value(value) => writer.push_value(value.clone()),
            Node::Inline(value) => writer.push_inlined(value),
            Node::Param(name) => {
                if name.is_empty() {
                    return Err(QueryError::EmptyName {
                        kind: "parameter name",
                        input: String::new(),
                        clause,
                    });
                }
                writer.check_reserved_prefix(name)?;
                writer.push_parameter_name(name);
            }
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
                base.render_grouped(writer, clause, base.is_operation())?;
                path.render_after_expression(writer, clause)?;
            }
            Node::Binary {
                operator,
                left,
                right,
            } => {
                left.render_grouped(writer, clause, left.needs_parentheses(*operator, false))?;
                writer.push_str(" ");
                writer.push_str(operator.text());
                writer.push_str(" ");
                right.render_grouped(writer, clause, right.needs_parentheses(*operator, true))?;
            }
            Node::Not(operand) => {
                writer.push_str("!");
                operand.render_grouped(writer, clause, operand.is_operation())?;
            }
            Node::Raw(raw) => raw.render(writer)?,
            Node::Subquery {
                statement,
                is_conditional,
            } => {
                writer.push_str("(");
                if *is_conditional && !whole_value {
                    let outer = writer.replace_if_value_clause(Some(clause));
                    let rendered = Sealed::render(&**statement, writer);
                    writer.replace_if_value_clause(outer);
                    rendered?;
                } else {
                    Sealed::render(&**statement, writer)?;
                }
                writer.push_str(")");
            }
            Node::Object(pairs) => Self::render_object(pairs, writer, clause)?,
            Node::Array(items) => {
                writer.push_str("[");
                for (position, item) in items.iter().enumerate() {
                    if position > 0 {
                        writer.push_str(", ");
                    }
                    item.render(writer, clause)?;
                }
                writer.push_str("]");
            }
            Node::Group(inner) => {
                writer.push_str("(");
                if whole_value {
                    writer.mark_whole_value();
                }
                inner.render(writer, clause)?;
                writer.push_str(")");
            }
            Node::Method {
                receiver,
                name,
                args,
            } => {
                if name.is_empty() {
                    return Err(QueryError::EmptyName {
                        kind: "method name",
                        input: String::new(),
                        clause,
                    });
                }
                receiver.render_grouped(writer, clause, receiver.is_grouped_receiver(writer))?;
                writer.push_str(".");
                writer.push_name(name);
                writer.push_str("(");
                for (position, arg) in args.iter().enumerate() {
                    if position > 0 {
                        writer.push_str(", ");
                    }
                    arg.render(writer, clause)?;
                }
                writer.push_str(")");
            }
        }
        Ok(())
    }

    /// Whether the receiver of a method needs parentheses: an operation, or
    /// a value written as text that SurrealDB would read differently before
    /// `.name()`: `-Infinity.len()` negates `Infinity.len()`, `1..3.x()`
    /// calls the method on `3`, and an open record-id range fails to parse
    /// (`person:1...x()`).
    fn is_grouped_receiver(&self, writer: &SqlWriter) -> bool {
        let value = match &self.node {
            Node::Inline(value) => value,
            Node::Value(value) if writer.inlines_values() => value,
            _ => return self.is_operation(),
        };
        let text = SqlWriter::inlined_text(value);
        matches!(value, Value::Range(_)) || text.starts_with('-') || text.ends_with("..")
    }

    /// Writes the expression as the whole value of a per-row clause, such
    /// as a `SET` value or a `WHERE` condition, where a `RETURN` inside an
    /// `IF` that is the whole value gives the `IF`'s value: such an `IF`
    /// is allowed, and an enclosing `IF` used as a value doesn't count.
    pub(crate) fn render_whole_value(
        &self, writer: &mut SqlWriter, clause: &'static str,
    ) -> Result<(), QueryError> {
        let outer = writer.replace_if_value_clause(None);
        writer.mark_whole_value();
        let rendered = self.render(writer, clause);
        writer.replace_if_value_clause(outer);
        rendered
    }

    fn render_object(
        pairs: &[(String, Self)], writer: &mut SqlWriter, clause: &'static str,
    ) -> Result<(), QueryError> {
        let mut keys = HashSet::with_capacity(pairs.len());
        if let Some((key, _)) = pairs.iter().find(|(key, _)| !keys.insert(key.as_str())) {
            return Err(QueryError::DuplicateKey { key: key.clone() });
        }
        if pairs.is_empty() {
            writer.push_str("{}");
            return Ok(());
        }
        writer.push_str("{ ");
        for (position, (key, value)) in pairs.iter().enumerate() {
            if position > 0 {
                writer.push_str(", ");
            }
            writer.push_str(&object_key(key));
            writer.push_str(": ");
            value.render(writer, clause)?;
        }
        writer.push_str(" }");
        Ok(())
    }

    fn render_grouped(
        &self, writer: &mut SqlWriter, clause: &'static str, parenthesize: bool,
    ) -> Result<(), QueryError> {
        if parenthesize {
            writer.push_str("(");
            self.render(writer, clause)?;
            writer.push_str(")");
            Ok(())
        } else {
            self.render(writer, clause)
        }
    }

    /// Whether the expression may stand bare as a `RELATE` end or edge:
    /// SurrealDB's parser takes only a parameter, a statement or `( expr )`
    /// there. A bound value renders as a generated parameter, but as text
    /// when `writer` inlines values; a nested statement and a group bring
    /// their own parentheses.
    pub(crate) fn renders_bare_in_relate(&self, writer: &SqlWriter) -> bool {
        match self.node {
            Node::Param(_) | Node::Subquery { .. } | Node::Group(_) => true,
            Node::Value(_) => !writer.inlines_values(),
            _ => false,
        }
    }

    /// Writes the expression as a `RELATE` end or edge: bare where
    /// [`renders_bare_in_relate`](Self::renders_bare_in_relate) allows it,
    /// in parentheses otherwise.
    pub(crate) fn render_in_relate(
        &self, writer: &mut SqlWriter, clause: &'static str,
    ) -> Result<(), QueryError> {
        let parenthesize = !self.renders_bare_in_relate(writer);
        self.render_grouped(writer, clause, parenthesize)
    }

    /// An operator expression, or a raw fragment, which may hold one:
    /// postfix paths and `!` bind tighter than it, so it needs parentheses
    /// under them.
    fn is_operation(&self) -> bool {
        matches!(self.node, Node::Binary { .. } | Node::Not(_) | Node::Raw(_))
    }

    /// Whether this operand of `parent` needs parentheses for the text to
    /// mean the tree. `!` binds tighter than every binary operator, and a
    /// right operand at the parent's level is grouped unless both are the
    /// same flat-chaining operator: `a - (b - c)`, and `a * (b / c)`, since
    /// integer division truncates (`3 * (7 / 2)` is 9, `3 * 7 / 2` is 10).
    /// A raw fragment is always grouped: its text may hold any operator.
    fn needs_parentheses(&self, parent: Operator, is_right: bool) -> bool {
        let operator = match self.node {
            Node::Binary { operator, .. } => operator,
            Node::Raw(_) => return true,
            _ => return false,
        };
        operator.level() < parent.level()
            || (operator.is_comparison() && parent.is_comparison())
            || operator.mixes_with(parent)
            || (is_right
                && operator.level() == parent.level()
                && !(operator == parent && parent.chains_flat()))
    }

    /// Whether the text starts `$name =`, which SurrealDB reads as a
    /// parameter declaration without `LET` when it starts a statement.
    fn starts_with_parameter_equals(&self) -> bool {
        match &self.node {
            Node::Binary { operator, left, .. } if !left.needs_parentheses(*operator, false) => {
                match left.node {
                    Node::Param(_) | Node::Value(_) => *operator == Operator::Eq,
                    _ => left.starts_with_parameter_equals(),
                }
            }
            _ => false,
        }
    }

    fn binary(self, operator: Operator, right: impl IntoExpr) -> Self {
        Self::from_node(Node::Binary {
            operator,
            left: Box::new(self),
            right: Box::new(right.into_expr()),
        })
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

impl From<Raw> for Expr {
    fn from(raw: Raw) -> Self {
        Self::from_node(Node::Raw(raw))
    }
}

impl Sealed for Expr {
    #[expect(
        private_interfaces,
        reason = "only this crate implements or calls it; outside the crate the trait can't be named"
    )]
    fn render(&self, writer: &mut SqlWriter) -> Result<(), QueryError> {
        writer.mark_whole_value();
        self.render_grouped(writer, "statement", self.starts_with_parameter_equals())
    }
}

impl Statement for Expr {}

impl<T: IntoExpr> Add<T> for Expr {
    type Output = Self;

    /// `self + other`.
    fn add(self, other: T) -> Self {
        self.binary(Operator::Add, other)
    }
}

impl<T: IntoExpr> Sub<T> for Expr {
    type Output = Self;

    /// `self - other`.
    fn sub(self, other: T) -> Self {
        self.binary(Operator::Sub, other)
    }
}

impl<T: IntoExpr> Mul<T> for Expr {
    type Output = Self;

    /// `self * other`.
    fn mul(self, other: T) -> Self {
        self.binary(Operator::Mul, other)
    }
}

impl<T: IntoExpr> Div<T> for Expr {
    type Output = Self;

    /// `self / other`. Two integers divide to an integer, truncated.
    fn div(self, other: T) -> Self {
        self.binary(Operator::Div, other)
    }
}

impl Not for Expr {
    type Output = Self;

    /// `!self`, or `!(..)` around an operator expression.
    fn not(self) -> Self {
        Self::from_node(Node::Not(Box::new(self)))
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
            Self::Binary {
                operator,
                left,
                right,
            } => formatter
                .debug_struct("Binary")
                .field("operator", operator)
                .field("left", left)
                .field("right", right)
                .finish(),
            Self::Not(operand) => formatter.debug_tuple("Not").field(operand).finish(),
            Self::Raw(raw) => raw.fmt(formatter),
            Self::Subquery { statement, .. } => {
                formatter.debug_tuple("Subquery").field(statement).finish()
            }
            Self::Object(pairs) => formatter
                .debug_map()
                .entries(pairs.iter().map(|(key, value)| (key, value)))
                .finish(),
            Self::Array(items) => formatter.debug_list().entries(items).finish(),
            Self::Group(inner) => formatter.debug_tuple("Group").field(inner).finish(),
            Self::Method {
                receiver,
                name,
                args,
            } => formatter
                .debug_struct("Method")
                .field("receiver", receiver)
                .field("name", name)
                .field("args", args)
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
    fn an_inlined_table_renders_as_type_table_alone_and_nested() {
        use crate::types::Table;
        assert_unbound(
            &Expr::inline(Table::from("person")),
            "type::table('person')",
        );
        assert_unbound(
            &Expr::inline(vec![Table::from("person").into_value(), 1_i64.into_value()]),
            "[type::table('person'), 1]",
        );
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
    fn filtered_graph_steps_render_on_expression_paths() {
        let user = || Expr::param("user");
        let query = built(
            &user()
                .outgoing(GraphStep::from("likes").condition(Expr::field("w").eq(1)))
                .outgoing("person"),
        )
        .unwrap();
        assert_eq!(query.sql(), "$user->(likes WHERE w = $qb_0)->person");
        assert_eq!(query.variables().len(), 1);
        assert_unbound(&user().outgoing(GraphStep::any()), "$user->?");
        assert_unbound(
            &user().incoming(GraphStep::tables(["a", "b"])),
            "$user<-(a, b)",
        );
        assert_unbound(
            &user().both(GraphStep::from("k").start(1).limit(2)),
            "$user<->(k LIMIT 2 START 1)",
        );
        assert_unbound(
            &(Expr::field("a") + Expr::field("b")).outgoing(GraphStep::from("t").alias("x")),
            "(a + b)->(t AS x)",
        );
        let error = built(&user().outgoing(GraphStep::tables(Vec::<&str>::new()))).unwrap_err();
        assert_eq!(
            error,
            QueryError::EmptyList {
                clause: "graph step"
            }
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

    fn a() -> Expr {
        Expr::field("a")
    }

    fn b() -> Expr {
        Expr::field("b")
    }

    fn c() -> Expr {
        Expr::field("c")
    }

    fn assert_all_unbound(cases: Vec<(Expr, &str)>) {
        for (expr, expected) in cases {
            assert_unbound(&expr, expected);
        }
    }

    #[test]
    fn each_operator_method_renders_its_operator() {
        assert_all_unbound(vec![
            (a().eq(b()), "a = b"),
            (a().ne(b()), "a != b"),
            (a().lt(b()), "a < b"),
            (a().lte(b()), "a <= b"),
            (a().gt(b()), "a > b"),
            (a().gte(b()), "a >= b"),
            (a().is_in(b()), "a IN b"),
            (a().not_in(b()), "a NOT IN b"),
            (a().all_inside(b()), "a ALLINSIDE b"),
            (a().any_inside(b()), "a ANYINSIDE b"),
            (a().none_inside(b()), "a NONEINSIDE b"),
            (a().contains(b()), "a CONTAINS b"),
            (a().contains_not(b()), "a CONTAINSNOT b"),
            (a().contains_all(b()), "a CONTAINSALL b"),
            (a().contains_any(b()), "a CONTAINSANY b"),
            (a().contains_none(b()), "a CONTAINSNONE b"),
            (a().matches(b()), "a @@ b"),
            (a().and(b()), "a AND b"),
            (a().or(b()), "a OR b"),
        ]);
    }

    #[test]
    fn the_is_methods_compare_with_none_and_null() {
        assert_all_unbound(vec![
            (Expr::field("x").is_none(), "x IS NONE"),
            (Expr::field("x").is_null(), "x IS NULL"),
            (Expr::field("x").is_not_none(), "x IS NOT NONE"),
            (Expr::field("x").is_not_null(), "x IS NOT NULL"),
            (
                Expr::field("deleted_at").eq(Expr::null()),
                "deleted_at = NULL",
            ),
            (Expr::field("x").eq(None::<i64>), "x = NONE"),
        ]);
    }

    #[test]
    fn bound_operands_are_numbered_in_the_order_of_the_text() {
        let expr = Expr::field("age")
            .gte(18_i64)
            .and(Expr::field("tags").contains("vip"));
        let query = built(&expr).unwrap();
        assert_eq!(query.sql(), "age >= $qb_0 AND tags CONTAINS $qb_1");
        assert_eq!(
            query.variables(),
            &variables(vec![
                ("qb_0", 18_i64.into_value()),
                ("qb_1", "vip".to_string().into_value()),
            ])
        );
    }

    #[test]
    fn a_right_grouped_tree_numbers_its_values_in_the_order_of_the_text() {
        let expr = Expr::value(1_i64) - (Expr::value(2_i64) - Expr::value(3_i64));
        let query = built(&expr).unwrap();
        assert_eq!(query.sql(), "$qb_0 - ($qb_1 - $qb_2)");
        assert_eq!(
            query.variables(),
            &variables(vec![
                ("qb_0", 1_i64.into_value()),
                ("qb_1", 2_i64.into_value()),
                ("qb_2", 3_i64.into_value()),
            ])
        );
    }

    #[test]
    fn rust_operators_render_arithmetic_and_negation() {
        let query = built(&(Expr::field("a") + 1_i64)).unwrap();
        assert_eq!(query.sql(), "a + $qb_0");
        assert_eq!(query.variables().get("qb_0"), Some(&1_i64.into_value()));
        assert_all_unbound(vec![
            (a() + b(), "a + b"),
            (a() - b(), "a - b"),
            (a() * b(), "a * b"),
            (a() / b(), "a / b"),
            (a() + Field::new("b"), "a + b"),
            (a() * Expr::inline(2_i64), "a * 2"),
            (!Expr::field("active"), "!active"),
        ]);
    }

    #[test]
    fn not_leaves_a_single_operand_bare() {
        assert_all_unbound(vec![
            (!Expr::field("active"), "!active"),
            (!Expr::param("flag"), "!$flag"),
            (!Expr::function("f", [Expr::field("x")]), "!f(x)"),
            (!Expr::inline(true), "!true"),
            (!Expr::none(), "!NONE"),
            (!Expr::param("user").part("active"), "!$user.active"),
        ]);
        assert_eq!(sql(&!Expr::value(true)), "!$qb_0");
    }

    #[test]
    fn not_wraps_an_operator_expression() {
        assert_all_unbound(vec![
            (!a().and(b()), "!(a AND b)"),
            (!!a(), "!(!a)"),
            (!(a() + b()), "!(a + b)"),
            (!a().eq(b()), "!(a = b)"),
            (!a().is_none(), "!(a IS NONE)"),
        ]);
    }

    #[test]
    fn not_as_an_operand_binds_tighter_than_every_operator() {
        assert_all_unbound(vec![
            ((!a()).and(b()), "!a AND b"),
            (b().or(!a()), "b OR !a"),
            ((!a()).eq(b()), "!a = b"),
            (!a() + b(), "!a + b"),
            (b() * !a(), "b * !a"),
            (b() - !a(), "b - !a"),
        ]);
    }

    #[test]
    fn mixed_precedence_keeps_the_grouping_of_the_tree() {
        assert_all_unbound(vec![
            (a().or(b()).and(c()), "(a OR b) AND c"),
            (a().or(b().and(c())), "a OR b AND c"),
            (!a().and(b()), "!(a AND b)"),
            ((a() + b()).gt(c()), "a + b > c"),
        ]);
    }

    #[test]
    fn chained_comparisons_and_same_level_right_operands_get_parentheses() {
        assert_all_unbound(vec![
            (a().eq(b()).eq(c()), "(a = b) = c"),
            (a().lt(b()).matches(c()), "(a < b) @@ c"),
            (a() - (b() - c()), "a - (b - c)"),
        ]);
    }

    #[test]
    fn every_comparison_inside_a_comparison_gets_parentheses() {
        assert_all_unbound(vec![
            (a().eq(b().eq(c())), "a = (b = c)"),
            (a().eq(b().lt(c())), "a = (b < c)"),
            (a().lt(b()).eq(c()), "(a < b) = c"),
            (a().matches(b()).eq(c()), "(a @@ b) = c"),
            (a().matches(b().lt(c())), "a @@ (b < c)"),
            (a().is_in(b()).is_none(), "(a IN b) IS NONE"),
            (
                a().contains(b()).ne(c().contains_not(b())),
                "(a CONTAINS b) != (c CONTAINSNOT b)",
            ),
            (a().gt(b()).and(b().lt(c())), "a > b AND b < c"),
        ]);
    }

    #[test]
    fn chains_of_and_or_plus_and_times_render_flat_whichever_side_nests() {
        assert_all_unbound(vec![
            (a().and(b()).and(c()), "a AND b AND c"),
            (a().and(b().and(c())), "a AND b AND c"),
            (a().or(b()).or(c()), "a OR b OR c"),
            (a().or(b().or(c())), "a OR b OR c"),
            (a() + b() + c(), "a + b + c"),
            (a() + (b() + c()), "a + b + c"),
            (a() * b() * c(), "a * b * c"),
            (a() * (b() * c()), "a * b * c"),
        ]);
    }

    #[test]
    fn minus_and_divide_group_only_a_right_operand() {
        assert_all_unbound(vec![
            (a() - b() - c(), "a - b - c"),
            (a() - (b() - c()), "a - (b - c)"),
            (a() / b() / c(), "a / b / c"),
            (a() / (b() / c()), "a / (b / c)"),
            (a() - (b() + c()), "a - (b + c)"),
            (a() / (b() * c()), "a / (b * c)"),
            (a() - b() + c(), "a - b + c"),
            (a() / b() * c(), "a / b * c"),
            (a() + b() - c(), "a + b - c"),
            (a() * b() / c(), "a * b / c"),
        ]);
    }

    #[test]
    fn a_mixed_right_operand_at_the_same_level_keeps_its_parentheses() {
        assert_all_unbound(vec![
            (a() + (b() - c()), "a + (b - c)"),
            (a() * (b() / c()), "a * (b / c)"),
        ]);
    }

    #[test]
    fn looser_operands_get_parentheses_on_either_side() {
        assert_all_unbound(vec![
            ((a() + b()) * c(), "(a + b) * c"),
            (c() * (a() + b()), "c * (a + b)"),
            ((a() - b()) / c(), "(a - b) / c"),
            (a().or(b()).and(c()), "(a OR b) AND c"),
            (c().and(a().or(b())), "c AND (a OR b)"),
            (a().and(b()).eq(c()), "(a AND b) = c"),
            (c().lt(a().or(b())), "c < (a OR b)"),
            (a().eq(b()) + c(), "(a = b) + c"),
            (a().matches(b()) * c(), "(a @@ b) * c"),
        ]);
    }

    #[test]
    fn tighter_operands_stay_bare() {
        assert_all_unbound(vec![
            (a() * b() + c(), "a * b + c"),
            (c() + a() * b(), "c + a * b"),
            (a().eq(b()).and(c()), "a = b AND c"),
            (a().and(b()).or(c().and(a())), "a AND b OR c AND a"),
            (a().lt(b() + c()), "a < b + c"),
            (a().eq(b() * c()), "a = b * c"),
        ]);
    }

    #[test]
    fn a_path_on_an_operator_expression_groups_its_base() {
        assert_all_unbound(vec![
            ((a() + b()).part("x"), "(a + b).x"),
            ((!a()).part("x"), "(!a).x"),
            (a().eq(b()).index(0), "(a = b)[0]"),
            ((a() + b()).outgoing("likes"), "(a + b)->likes"),
            ((a() + b()).part("x").index(1), "(a + b).x[1]"),
            ((a() + b()).part("x").eq(c()), "(a + b).x = c"),
        ]);
    }

    #[test]
    fn nullish_or_and_truthy_or_render_their_operators() {
        let query = built(&Expr::field("recovery_key_secret").nullish_or(1_i64)).unwrap();
        assert_eq!(query.sql(), "recovery_key_secret ?? $qb_0");
        assert_eq!(query.variables().get("qb_0"), Some(&1_i64.into_value()));
        assert_all_unbound(vec![
            (a().nullish_or(b()), "a ?? b"),
            (a().truthy_or(b()), "a ?: b"),
        ]);
    }

    #[test]
    fn nullish_or_and_truthy_or_bind_looser_than_or() {
        assert_all_unbound(vec![
            (a().or(b()).nullish_or(c()), "a OR b ?? c"),
            (a().or(b().nullish_or(c())), "a OR (b ?? c)"),
            (a().nullish_or(b()).or(c()), "(a ?? b) OR c"),
            (a().nullish_or(b().or(c())), "a ?? b OR c"),
            (a().and(b()).truthy_or(c()), "a AND b ?: c"),
            (a().truthy_or(b()).and(c()), "(a ?: b) AND c"),
            (c().and(a().truthy_or(b())), "c AND (a ?: b)"),
        ]);
    }

    #[test]
    fn chains_of_nullish_or_or_truthy_or_render_flat_whichever_side_nests() {
        assert_all_unbound(vec![
            (a().nullish_or(b()).nullish_or(c()), "a ?? b ?? c"),
            (a().nullish_or(b().nullish_or(c())), "a ?? b ?? c"),
            (a().truthy_or(b()).truthy_or(c()), "a ?: b ?: c"),
            (a().truthy_or(b().truthy_or(c())), "a ?: b ?: c"),
        ]);
    }

    #[test]
    fn a_mix_of_nullish_or_and_truthy_or_is_grouped_on_either_side() {
        assert_all_unbound(vec![
            (a().nullish_or(b()).truthy_or(c()), "(a ?? b) ?: c"),
            (a().nullish_or(b().truthy_or(c())), "a ?? (b ?: c)"),
            (a().truthy_or(b()).nullish_or(c()), "(a ?: b) ?? c"),
            (a().truthy_or(b().nullish_or(c())), "a ?: (b ?? c)"),
        ]);
    }

    #[test]
    fn nullish_or_under_a_comparison_arithmetic_not_or_a_path_is_grouped() {
        assert_all_unbound(vec![
            (a().nullish_or(b()).eq(c()), "(a ?? b) = c"),
            (c().eq(a().nullish_or(b())), "c = (a ?? b)"),
            (a().eq(b()).nullish_or(c()), "a = b ?? c"),
            (a().nullish_or(b()) + c(), "(a ?? b) + c"),
            (c() + a().truthy_or(b()), "c + (a ?: b)"),
            ((a() + b()).nullish_or(c()), "a + b ?? c"),
            (!a().nullish_or(b()), "!(a ?? b)"),
            ((!a()).nullish_or(b()), "!a ?? b"),
            (a().nullish_or(b()).part("x"), "(a ?? b).x"),
            (a().truthy_or(b()).index(0), "(a ?: b)[0]"),
        ]);
    }

    #[test]
    fn a_statement_starting_with_a_parameter_and_equals_under_nullish_or_is_grouped() {
        let expr = Expr::param("x").eq(1_i64).nullish_or(2_i64);
        assert_eq!(statement_sql(&expr), "($x = $qb_0 ?? $qb_1)");
        let expr = Expr::param("x").nullish_or(2_i64);
        assert_eq!(statement_sql(&expr), "$x ?? $qb_0");
    }

    #[test]
    fn an_error_in_an_operand_fails_the_expression() {
        let error = built(&Expr::field("a").eq(Expr::field(""))).unwrap_err();
        assert_eq!(error.to_string(), "empty field path in `where`");
        let expr = !(Expr::function("bad name", Vec::<Expr>::new()) + 1_i64);
        assert!(matches!(
            built(&expr),
            Err(QueryError::InvalidFunctionName { name }) if name == "bad name"
        ));
    }

    #[test]
    fn debug_shows_operators_and_redacts_their_values() {
        let expr = !(Expr::field("password").eq("hunter2-secret") + Expr::inline(1_i64));
        let debug = format!("{expr:?}");
        assert!(!debug.contains("hunter2"), "{debug}");
        assert!(debug.contains("<redacted>"), "{debug}");
        assert!(
            debug.starts_with("Expr(Not(Expr(Binary { operator: Add"),
            "{debug}"
        );
        assert!(debug.contains("operator: Eq"), "{debug}");
        assert!(debug.contains("Inline(1)"), "{debug}");
    }

    #[test]
    fn a_parameter_with_the_reserved_prefix_fails_naming_it() {
        for name in ["qb_x", "qb_0", "qb_", "qb_ x"] {
            let error = built(&Expr::param(name)).unwrap_err();
            assert_eq!(
                error.to_string(),
                format!("variable `{name}` uses the reserved prefix `qb_`")
            );
        }
        let nested = Expr::field("a").eq(Expr::param("qb_x").part("id"));
        assert!(matches!(
            built(&nested),
            Err(QueryError::ReservedPrefix { name, prefix }) if name == "qb_x" && prefix == "qb_"
        ));
    }

    #[test]
    fn an_empty_parameter_name_fails_naming_the_clause() {
        let error = built(&Expr::param("")).unwrap_err();
        assert_eq!(error.to_string(), "empty parameter name in `where`");
        let nested = Expr::field("owner").eq(Expr::param("").part("id"));
        assert!(matches!(
            built(&nested),
            Err(QueryError::EmptyName { kind: "parameter name", ref input, clause: "where" })
                if input.is_empty()
        ));
    }

    #[test]
    fn a_parameter_differing_from_the_prefix_in_case_or_shape_is_allowed() {
        assert_unbound(&Expr::param("QB_x"), "$QB_x");
        assert_unbound(&Expr::param("qbx"), "$qbx");
        assert_unbound(&Expr::param("a qb_"), "$`a qb_`");
    }

    #[test]
    fn a_raw_inside_an_expression_keeps_the_generated_numbering() {
        let expr = Expr::field("a")
            .gt(Raw::new("$min + $qb_0").bind("min", 5_i64))
            .and(Expr::field("b").eq(7_i64));
        let expr = (Expr::value(1_i64) + Expr::field("c")).lt(9_i64).or(expr);
        let query = built(&expr).unwrap();
        assert_eq!(
            query.sql(),
            "$qb_0 + c < $qb_1 OR a > ($min + $qb_0) AND b = $qb_2"
        );
        assert_eq!(
            query.variables(),
            &variables(vec![
                ("qb_0", 1_i64.into_value()),
                ("qb_1", 9_i64.into_value()),
                ("min", 5_i64.into_value()),
                ("qb_2", 7_i64.into_value()),
            ])
        );
    }

    #[test]
    fn one_name_bound_to_one_value_in_two_fragments_is_one_variable() {
        let expr = Expr::field("a")
            .eq(Raw::new("$x").bind("x", 1_i64))
            .or(Expr::field("b").eq(Raw::new("$x + 1").bind("x", 1_i64)));
        let query = built(&expr).unwrap();
        assert_eq!(query.sql(), "a = ($x) OR b = ($x + 1)");
        assert_eq!(
            query.variables(),
            &variables(vec![("x", 1_i64.into_value())])
        );
    }

    #[test]
    fn one_name_bound_to_two_values_in_two_fragments_fails_naming_it() {
        let expr = Expr::function(
            "f",
            [
                Raw::new("$x").bind("x", 1_i64),
                Raw::new("$x").bind("x", 2_i64),
            ],
        );
        let error = built(&expr).unwrap_err();
        assert!(matches!(&error, QueryError::ConflictingBinding { name } if name == "x"));
        assert!(error.to_string().contains("`x`"), "{error}");
    }

    #[test]
    fn invalid_bind_names_in_a_nested_raw_fail_naming_the_variable() {
        for name in ["qb_x", "", "a b", "1a"] {
            let expr = Expr::field("a").eq(Raw::new("1").bind(name, 1_i64));
            let error = built(&expr).unwrap_err();
            assert!(
                matches!(
                    &error,
                    QueryError::ReservedPrefix { name: reported, .. }
                        | QueryError::InvalidBindName { name: reported }
                        if reported == name
                ),
                "{name:?}: {error:?}"
            );
        }
    }

    #[test]
    fn a_raw_is_wrapped_as_an_operand_and_bare_elsewhere() {
        let raw = || Raw::new("a OR b");
        assert_unbound(&raw().into_expr(), "a OR b");
        assert_unbound(&raw().into_expr().and(Expr::field("c")), "(a OR b) AND c");
        assert_unbound(&Expr::field("c").and(raw()), "c AND (a OR b)");
        assert_unbound(&!raw().into_expr(), "!(a OR b)");
        assert_unbound(&raw().into_expr().part("x"), "(a OR b).x");
        assert_unbound(&raw().into_expr().index(0), "(a OR b)[0]");
        assert_unbound(&Expr::function("f", [raw(), raw()]), "f(a OR b, a OR b)");
        assert_unbound(&raw().into_expr().eq(raw()), "(a OR b) = (a OR b)");
    }

    #[test]
    fn an_expr_statement_renders_its_text_without_a_semicolon() {
        let expr = Expr::field("a").gte(18_i64).and(Expr::param("user"));
        let mut writer = SqlWriter::new();
        Sealed::render(&expr, &mut writer).unwrap();
        let query = writer.finish();
        assert_eq!(query.sql(), "a >= $qb_0 AND $user");
        assert_eq!(
            query.variables(),
            &variables(vec![("qb_0", 18_i64.into_value())])
        );
    }

    fn statement_sql(expr: &Expr) -> String {
        let mut writer = SqlWriter::new();
        Sealed::render(expr, &mut writer).unwrap();
        writer.finish().sql().to_string()
    }

    #[test]
    fn an_expr_statement_starting_with_a_parameter_and_equals_renders_in_parentheses() {
        assert_eq!(statement_sql(&Expr::param("a").eq(1_i64)), "($a = $qb_0)");
        assert_eq!(
            statement_sql(&Expr::value(3_i64).eq(3_i64)),
            "($qb_0 = $qb_1)"
        );
        assert_eq!(
            statement_sql(&Expr::param("a").eq(1_i64).and(Expr::field("b"))),
            "($a = $qb_0 AND b)"
        );
    }

    #[test]
    fn an_expr_statement_without_a_leading_parameter_and_equals_renders_bare() {
        assert_eq!(statement_sql(&Expr::param("a").ne(1_i64)), "$a != $qb_0");
        assert_eq!(statement_sql(&(Expr::param("a") + 1_i64)), "$a + $qb_0");
        assert_eq!(
            statement_sql(&Expr::param("a").part("age").eq(10_i64)),
            "$a.age = $qb_0"
        );
        assert_eq!(statement_sql(&Expr::field("a").eq(1_i64)), "a = $qb_0");
        assert_eq!(statement_sql(&Expr::inline(1_i64).eq(1_i64)), "1 = $qb_0");
        assert_eq!(
            statement_sql(&Expr::field("b").and(Expr::param("a").eq(1_i64))),
            "b AND $a = $qb_0"
        );
    }

    #[test]
    fn an_expr_statement_names_the_statement_in_its_errors() {
        let mut writer = SqlWriter::new();
        let error = Sealed::render(&Expr::field(""), &mut writer).unwrap_err();
        assert_eq!(error.to_string(), "empty field path in `statement`");
    }

    #[test]
    fn a_nested_statement_renders_in_parentheses_and_numbers_on() {
        let nested = Expr::from_statement(Expr::value(2_i64) + 3_i64);
        let query = built(&Expr::value(1_i64).eq(nested)).unwrap();
        assert_eq!(query.sql(), "$qb_0 = ($qb_1 + $qb_2)");
        assert_eq!(
            query.variables(),
            &variables(vec![
                ("qb_0", 1_i64.into_value()),
                ("qb_1", 2_i64.into_value()),
                ("qb_2", 3_i64.into_value()),
            ])
        );
    }

    #[test]
    fn a_nested_statement_adds_no_second_pair_of_parentheses() {
        let nested = || Expr::from_statement(Expr::field("a").or(Expr::field("b")));
        assert_unbound(&nested(), "(a OR b)");
        assert_unbound(&nested().and(Expr::field("c")), "(a OR b) AND c");
        assert_unbound(&Expr::field("c").and(nested()), "c AND (a OR b)");
        assert_unbound(&!nested(), "!(a OR b)");
        assert_unbound(&nested().part("x"), "(a OR b).x");
        assert_unbound(&Expr::function("f", [nested()]), "f((a OR b))");
    }

    #[test]
    fn a_nested_raw_statement_keeps_its_bindings() {
        let nested = Expr::from_statement(Raw::new("$x + 1").bind("x", 5_i64));
        let query = built(&Expr::value(1_i64).lt(nested)).unwrap();
        assert_eq!(query.sql(), "$qb_0 < ($x + 1)");
        assert_eq!(
            query.variables(),
            &variables(vec![
                ("qb_0", 1_i64.into_value()),
                ("x", 5_i64.into_value())
            ])
        );
    }

    #[test]
    fn a_nested_statement_error_is_the_outer_error() {
        let nested = Expr::from_statement(Expr::field("a..b"));
        let error = built(&Expr::field("x").eq(nested)).unwrap_err();
        assert_eq!(
            error.to_string(),
            "empty part in field path `a..b` in `statement`"
        );
    }

    #[test]
    fn subquery_wraps_a_builder_and_leaves_an_expr_as_it_is() {
        let select = crate::query::Select::value(Expr::field("a")).from("t");
        assert_unbound(&Expr::subquery(select), "(SELECT VALUE a FROM t)");
        assert_unbound(&Expr::subquery(Expr::field("a")), "a");
    }

    #[test]
    fn a_nested_statement_debug_hides_its_values() {
        let nested = Expr::from_statement(Expr::value("secret".to_string()));
        let printed = format!("{:?}", nested.clone());
        assert!(printed.contains("Subquery"), "{printed}");
        assert!(printed.contains("<redacted>"), "{printed}");
        assert!(!printed.contains("secret"), "{printed}");
    }

    fn bare_in_relate(expr: &Expr) -> bool {
        expr.renders_bare_in_relate(&SqlWriter::new())
    }

    fn bare_in_relate_inlined(expr: &Expr) -> bool {
        let options = BuildOptions::new().inline_trusted_values();
        expr.renders_bare_in_relate(&SqlWriter::from_options(options).unwrap())
    }

    #[test]
    fn a_parameter_stands_bare_in_relate() {
        assert!(bare_in_relate(&Expr::param("user")));
        assert!(bare_in_relate_inlined(&Expr::param("user")));
    }

    #[test]
    fn a_bound_value_stands_bare_in_relate_unless_values_are_inlined() {
        let record = Expr::value(RecordId::new("person", "tobie"));
        assert!(bare_in_relate(&record));
        assert!(!bare_in_relate_inlined(&record));
        assert!(bare_in_relate(&Expr::value(vec![1, 2])));
    }

    #[test]
    fn a_nested_statement_stands_bare_in_relate() {
        let select = Expr::subquery(crate::query::Select::value(Expr::field("id")).from("t"));
        assert!(bare_in_relate(&select));
        assert!(bare_in_relate_inlined(&select));
    }

    #[test]
    fn a_path_an_operator_a_field_and_a_raw_need_parentheses_in_relate() {
        for expr in [
            Expr::param("user").part("id"),
            Expr::value(RecordId::new("person", 1)).outgoing("likes"),
            Expr::param("a").eq(1),
            !Expr::param("a"),
            Expr::field("id"),
            Expr::from(Raw::new("person:1")),
            Expr::function("type::record", [Expr::param("id")]),
        ] {
            assert!(!bare_in_relate(&expr), "{expr:?}");
        }
    }

    #[test]
    fn a_value_written_as_text_needs_parentheses_in_relate() {
        for expr in [
            Expr::inline(RecordId::new("person", 1)),
            Expr::none(),
            Expr::null(),
            Expr::value(None::<i64>),
        ] {
            assert!(!bare_in_relate(&expr), "{expr:?}");
            assert!(!bare_in_relate_inlined(&expr), "{expr:?}");
        }
    }

    #[test]
    fn call_renders_the_name_with_empty_parentheses() {
        assert_unbound(&Expr::call("time::now"), "time::now()");
        assert_unbound(
            &Expr::field("expires_at").gt(Expr::call("time::now")),
            "expires_at > time::now()",
        );
    }

    #[test]
    fn call_checks_the_name_as_function_does() {
        for name in ["", "time::", "a b", "1x", "time::now()"] {
            assert_eq!(
                built(&Expr::call(name)).unwrap_err(),
                QueryError::InvalidFunctionName {
                    name: name.to_string()
                },
                "{name}"
            );
        }
    }

    #[test]
    fn object_keys_render_bare_when_they_are_identifiers_and_quoted_otherwise() {
        let cases = [
            ("value", "value"),
            ("select", "select"),
            ("NONE", "NONE"),
            ("_x1", "_x1"),
            ("nan", "nan"),
            ("NaN", "'NaN'"),
            ("Infinity", "'Infinity'"),
            ("a-b", "'a-b'"),
            ("", "''"),
            ("1a", "'1a'"),
            ("it's", r"'it\'s'"),
            (r"back\slash", r"'back\\slash'"),
            ("é", "'é'"),
        ];
        for (key, expected) in cases {
            assert_unbound(
                &Expr::object([(key, Expr::inline(1))]),
                &format!("{{ {expected}: 1 }}"),
            );
        }
    }

    #[test]
    fn empty_object_and_array_render_without_spaces() {
        assert_unbound(&Expr::object(Vec::<(&str, Expr)>::new()), "{}");
        assert_unbound(&Expr::array(Vec::<Expr>::new()), "[]");
    }

    #[test]
    fn object_and_array_values_bind_in_text_order_at_any_depth() {
        let expr = Expr::object([
            ("a", Expr::value(1)),
            (
                "b",
                Expr::array([
                    Expr::value(2),
                    Expr::object([("c", Expr::value(3))]),
                    Expr::array(Vec::<Expr>::new()),
                ]),
            ),
            ("d", Expr::object(Vec::<(&str, Expr)>::new())),
        ]);
        let query = built(&expr).unwrap();
        assert_eq!(
            query.sql(),
            "{ a: $qb_0, b: [$qb_1, { c: $qb_2 }, []], d: {} }"
        );
        assert_eq!(
            query.variables(),
            &variables(vec![
                ("qb_0", 1.into_value()),
                ("qb_1", 2.into_value()),
                ("qb_2", 3.into_value()),
            ])
        );
    }

    #[test]
    fn the_same_key_twice_is_a_duplicate_key_at_any_depth() {
        let duplicate = |key: &str| QueryError::DuplicateKey {
            key: key.to_string(),
        };
        let flat = Expr::object([("a", 1), ("b", 2), ("a", 3)]);
        assert_eq!(built(&flat).unwrap_err(), duplicate("a"));
        let empty = Expr::object([("", 1), ("", 2)]);
        assert_eq!(built(&empty).unwrap_err(), duplicate(""));
        let nested = Expr::array([Expr::object([("x", 1), ("x", 2)])]);
        assert_eq!(built(&nested).unwrap_err(), duplicate("x"));
    }

    #[test]
    fn keys_that_differ_only_in_case_are_different_keys() {
        assert_unbound(
            &Expr::object([("a", Expr::inline(1)), ("A", Expr::inline(2))]),
            "{ a: 1, A: 2 }",
        );
    }

    #[test]
    fn an_object_or_array_takes_a_path_without_parentheses() {
        assert_unbound(
            &Expr::object([("a", Expr::inline(1))]).part("a"),
            "{ a: 1 }.a",
        );
        assert_unbound(&Expr::array([Expr::inline(1)]).index(0), "[1][0]");
    }

    #[test]
    fn an_object_as_a_statement_renders_bare() {
        let mut writer = SqlWriter::new();
        Sealed::render(&Expr::object([("a", Expr::inline(1))]), &mut writer).unwrap();
        assert_eq!(writer.finish().sql(), "{ a: 1 }");
    }

    #[test]
    fn debug_shows_object_keys_and_redacts_their_bound_values() {
        let debug = format!("{:?}", Expr::object([("secret", "hunter3")]));
        assert!(debug.contains("secret"), "{debug}");
        assert!(!debug.contains("hunter3"), "{debug}");
        let debug = format!("{:?}", Expr::array(["hunter3"]));
        assert!(!debug.contains("hunter3"), "{debug}");
    }

    #[test]
    fn an_object_or_array_needs_parentheses_in_relate() {
        assert!(!bare_in_relate(&Expr::object([("a", 1)])));
        assert!(!bare_in_relate(&Expr::array([1])));
    }

    #[test]
    fn a_group_renders_its_value_in_one_pair_of_parentheses() {
        assert_unbound(
            &Expr::group(Expr::field("items").part("tags")).index(0),
            "(items.tags)[0]",
        );
        assert_unbound(&Expr::group(Expr::group(Expr::field("a"))), "(a)");
        let subquery = Expr::subquery(crate::query::Select::all().from("person"));
        assert_unbound(&Expr::group(subquery), "(SELECT * FROM person)");
        assert_unbound(&Expr::group(Raw::new("1 + 2")).part("x"), "(1 + 2).x");
        let grouped_sum = Expr::group(Expr::field("a") + Expr::field("b")) * Expr::field("c");
        assert_unbound(&grouped_sum, "(a + b) * c");
        assert_unbound(
            &Expr::group(Expr::param("a").part("b")).call_method("len"),
            "($a.b).len()",
        );
    }

    #[test]
    fn an_error_inside_a_group_names_the_clause_the_group_sits_in() {
        let error = built(&Expr::group(Expr::field(""))).unwrap_err();
        assert_eq!(error.to_string(), "empty field path in `where`");
    }

    #[test]
    fn a_group_renders_bare_in_relate() {
        assert!(Expr::group(Expr::field("a")).renders_bare_in_relate(&SqlWriter::new()));
    }

    #[test]
    fn method_values_number_in_text_order_receiver_first() {
        let expr = Expr::value("a,b")
            .method("split", [","])
            .method("slice", [Expr::value(0), Expr::value(1)]);
        let query = built(&expr).unwrap();
        assert_eq!(query.sql(), "$qb_0.`split`($qb_1).slice($qb_2, $qb_3)");
        assert_eq!(
            query.variables(),
            &variables(vec![
                ("qb_0", "a,b".into_value()),
                ("qb_1", ",".into_value()),
                ("qb_2", 0_i64.into_value()),
                ("qb_3", 1_i64.into_value()),
            ])
        );
    }

    #[test]
    fn a_method_receiver_is_grouped_only_when_its_text_needs_it() {
        let cases = [
            (Expr::field("a") + 1_i64, false, "(a + $qb_0).len()"),
            (!Expr::field("a"), false, "(!a).len()"),
            (Expr::from(Raw::new("a")), false, "(a).len()"),
            (Expr::inline(-5_i64), false, "(-5).len()"),
            (Expr::inline(f64::NEG_INFINITY), false, "(-Infinity).len()"),
            (
                Expr::inline(crate::types::Range::from(1_i64..3)),
                false,
                "(1..3).len()",
            ),
            (Expr::inline(5_i64), false, "5.len()"),
            (
                Expr::inline(RecordId::new(
                    "person",
                    crate::types::RecordIdKeyRange::from(1_i64..),
                )),
                false,
                "(person:1..).len()",
            ),
            (
                Expr::inline(RecordId::new(
                    "person",
                    crate::types::RecordIdKeyRange::from(1_i64..3),
                )),
                false,
                "person:1..3.len()",
            ),
            (Expr::inline("-a"), false, "'-a'.len()"),
            (Expr::field("a"), false, "a.len()"),
            (Expr::param("a"), false, "$a.len()"),
            (Expr::call("time::now"), false, "time::now().len()"),
            (Expr::value(-5_i64), false, "$qb_0.len()"),
            (Expr::value(-5_i64), true, "(-5).len()"),
            (Expr::value(5_i64), true, "5.len()"),
        ];
        for (receiver, inline, expected) in cases {
            let mut writer = if inline {
                SqlWriter::from_options(BuildOptions::new().inline_trusted_values()).unwrap()
            } else {
                SqlWriter::new()
            };
            receiver
                .call_method("len")
                .render(&mut writer, "where")
                .unwrap();
            assert_eq!(writer.finish().sql(), expected);
        }
    }

    #[test]
    fn method_names_are_escaped_like_field_parts() {
        for (name, expected) in [
            ("len", "a.len()"),
            ("uppercase", "a.`uppercase`()"),
            ("SELECT", "a.`SELECT`()"),
            ("NaN", "a.`NaN`()"),
            ("Infinity", "a.`Infinity`()"),
            ("nan", "a.nan()"),
            ("odd-name", "a.`odd-name`()"),
            ("back`tick", "a.`back\\`tick`()"),
        ] {
            assert_unbound(&Expr::field("a").call_method(name), expected);
        }
    }

    #[test]
    fn an_empty_method_name_fails_naming_the_clause() {
        let error = built(&Expr::field("a").call_method("")).unwrap_err();
        assert_eq!(
            error,
            QueryError::EmptyName {
                kind: "method name",
                input: String::new(),
                clause: "where"
            }
        );
    }

    #[test]
    fn debug_of_a_group_and_a_method_hides_bound_values() {
        let expr = Expr::group(Expr::value("secret")).method("concat", ["hidden"]);
        let printed = format!("{expr:?}");
        assert!(
            !printed.contains("secret") && !printed.contains("hidden"),
            "{printed}"
        );
        assert!(
            printed.contains("Group") && printed.contains("concat"),
            "{printed}"
        );
    }
}
