use super::GraphStep;
use crate::query::QueryError;
use crate::query::sql_writer::SqlWriter;

/// A field path: field names, `.*`, `[n]` and graph steps.
///
/// Each name is written bare when SurrealQL reads it as a name, and in
/// backticks otherwise, so `value.select` renders `` `value`.`select` ``.
///
/// | Path | SurrealQL |
/// |---|---|
/// | `Field::new("address.city")` | `address.city` |
/// | `Field::new("tags").all()` | `tags.*` |
/// | `Field::new("tags").index(0)` | `tags[0]` |
/// | `Field::graph().outgoing("likes").outgoing("article")` | `->likes->article` |
/// | `Field::graph().incoming("likes").incoming("person")` | `<-likes<-person` |
/// | `Field::graph().both("knows")` | `<->knows` |
/// | `Field::new("friends").outgoing("likes")` | `friends->likes` |
/// | `Field::graph().outgoing(GraphStep::any().limit(5))` | `->(? LIMIT 5)` |
/// | `Field::from_parts(["a.b", "c"])` | `` `a.b`.c `` |
///
/// A graph step takes a [`GraphStep`], so it may filter the edges; its
/// condition binds its values like any [`Expr`](super::Expr). An empty
/// name, path or part makes `build` fail with [`QueryError::EmptyName`].
///
/// ```
/// use surrealdb_extra::query::{Expr, Field};
///
/// let city = Field::new("address").part("city");
/// let built = Expr::field(city).build()?;
/// assert_eq!(built.sql(), "address.city");
/// assert_eq!(Expr::field("address.city").build()?.sql(), built.sql());
/// # Ok::<(), surrealdb_extra::query::QueryError>(())
/// ```
#[derive(Clone, Debug)]
pub struct Field {
    steps: Vec<Step>,
    empty: Option<EmptyInput>,
}

#[derive(Clone, Debug)]
enum Step {
    Part(String),
    All,
    Index(i64),
    Outgoing(Box<GraphStep>),
    Incoming(Box<GraphStep>),
    Both(Box<GraphStep>),
}

/// The first empty input the path was given, reported when it renders.
#[derive(Clone, Debug, PartialEq, Eq)]
struct EmptyInput {
    kind: &'static str,
    input: String,
}

impl Field {
    /// A path split on `.`. `[`, `*` and `->` are part of a name here:
    /// `Field::new("tags[0]")` is the one field `` `tags[0]` ``; use
    /// [`index`](Self::index), [`all`](Self::all) and the graph steps for
    /// those forms.
    pub fn new(path: impl Into<String>) -> Self {
        let path = path.into();
        let mut field = Self::empty_path();
        for part in path.split('.') {
            field.steps.push(Step::Part(part.to_string()));
        }
        if path.split('.').any(str::is_empty) {
            field.report_empty("field path", path);
        }
        field
    }

    /// A path of the parts as given, so a name may contain a dot:
    /// `Field::from_parts(["a.b", "c"])` renders `` `a.b`.c ``.
    pub fn from_parts<I>(parts: I) -> Self
    where
        I: IntoIterator,
        I::Item: Into<String>,
    {
        let mut field = Self::empty_path();
        let mut any_empty = false;
        for part in parts {
            let part = part.into();
            any_empty |= part.is_empty();
            field.steps.push(Step::Part(part));
        }
        if any_empty {
            let input = field.joined_parts();
            field.report_empty("field path", input);
        }
        field
    }

    /// A path that starts at a graph step, such as
    /// `Field::graph().outgoing("likes")` for `->likes`.
    ///
    /// A path whose first step is [`all`](Self::all) or
    /// [`index`](Self::index) has no field for it to apply to, and makes
    /// `build` fail with [`QueryError::EmptyName`].
    pub fn graph() -> Self {
        Self::empty_path()
    }

    /// Adds the field `name`: `.name`.
    #[must_use]
    pub fn part(mut self, name: impl Into<String>) -> Self {
        let name = name.into();
        if name.is_empty() {
            self.report_empty("field part", String::new());
        }
        self.steps.push(Step::Part(name));
        self
    }

    /// Adds every value of the field: `.*`.
    #[must_use]
    pub fn all(mut self) -> Self {
        self.steps.push(Step::All);
        self
    }

    /// Adds the array element at `index`: `[index]`.
    #[must_use]
    pub fn index(mut self, index: i64) -> Self {
        self.steps.push(Step::Index(index));
        self
    }

    /// Adds an outgoing graph step: `->likes`, or `->(likes WHERE ..)` for
    /// a filtered [`GraphStep`].
    #[must_use]
    pub fn outgoing(self, step: impl Into<GraphStep>) -> Self {
        self.graph_step(step, Step::Outgoing)
    }

    /// Adds an incoming graph step: `<-likes`, or `<-(likes WHERE ..)` for
    /// a filtered [`GraphStep`].
    #[must_use]
    pub fn incoming(self, step: impl Into<GraphStep>) -> Self {
        self.graph_step(step, Step::Incoming)
    }

    /// Adds a graph step in both directions: `<->likes`, or
    /// `<->(likes WHERE ..)` for a filtered [`GraphStep`].
    #[must_use]
    pub fn both(self, step: impl Into<GraphStep>) -> Self {
        self.graph_step(step, Step::Both)
    }

    /// Writes the path, or fails on an empty name, path or part. `clause`
    /// names where the path was given, such as `omit`.
    pub(crate) fn render(
        &self, writer: &mut SqlWriter, clause: &'static str,
    ) -> Result<(), QueryError> {
        self.check_empty_input(clause)?;
        if self.steps.is_empty() {
            return Err(QueryError::EmptyName {
                kind: "field path",
                input: String::new(),
                clause,
            });
        }
        let leading_step = match self.steps.first() {
            Some(Step::All) => Some("*".to_string()),
            Some(Step::Index(index)) => Some(format!("[{index}]")),
            _ => None,
        };
        if let Some(input) = leading_step {
            return Err(QueryError::EmptyName {
                kind: "field path",
                input,
                clause,
            });
        }
        self.write_steps(writer, false, clause)
    }

    /// Writes the paths joined with `, `, or fails on an empty list, naming
    /// `clause`.
    pub(crate) fn render_all(
        fields: &[Self], writer: &mut SqlWriter, clause: &'static str,
    ) -> Result<(), QueryError> {
        if fields.is_empty() {
            return Err(QueryError::EmptyList { clause });
        }
        for (position, field) in fields.iter().enumerate() {
            if position > 0 {
                writer.push_str(", ");
            }
            field.render(writer, clause)?;
        }
        Ok(())
    }

    /// Writes the steps as a path on an expression already written, so the
    /// first part gets its dot: `$user` then `.id`. `clause` is as for
    /// [`render`](Self::render).
    pub(crate) fn render_after_expression(
        &self, writer: &mut SqlWriter, clause: &'static str,
    ) -> Result<(), QueryError> {
        self.check_empty_input(clause)?;
        self.write_steps(writer, true, clause)
    }

    fn check_empty_input(&self, clause: &'static str) -> Result<(), QueryError> {
        match &self.empty {
            Some(EmptyInput { kind, input }) => Err(QueryError::EmptyName {
                kind,
                input: input.clone(),
                clause,
            }),
            None => Ok(()),
        }
    }

    fn write_steps(
        &self, writer: &mut SqlWriter, after_expression: bool, clause: &'static str,
    ) -> Result<(), QueryError> {
        for (position, step) in self.steps.iter().enumerate() {
            match step {
                Step::Part(name) => {
                    if after_expression || position > 0 {
                        writer.push_str(".");
                    }
                    writer.push_name(name);
                }
                Step::All => writer.push_str(".*"),
                Step::Index(index) => writer.push_str(&format!("[{index}]")),
                Step::Outgoing(step) => {
                    writer.push_str("->");
                    step.render(writer, clause)?;
                }
                Step::Incoming(step) => {
                    writer.push_str("<-");
                    step.render(writer, clause)?;
                }
                Step::Both(step) => {
                    writer.push_str("<->");
                    step.render(writer, clause)?;
                }
            }
        }
        Ok(())
    }

    fn empty_path() -> Self {
        Self {
            steps: Vec::new(),
            empty: None,
        }
    }

    fn graph_step(
        mut self, graph_step: impl Into<GraphStep>, step: fn(Box<GraphStep>) -> Step,
    ) -> Self {
        let graph_step = graph_step.into();
        if graph_step.has_empty_table() {
            self.report_empty("graph table", String::new());
        }
        self.steps.push(step(Box::new(graph_step)));
        self
    }

    /// Keeps the first empty input: the one the caller wrote first.
    fn report_empty(&mut self, kind: &'static str, input: String) {
        if self.empty.is_none() {
            self.empty = Some(EmptyInput { kind, input });
        }
    }

    fn joined_parts(&self) -> String {
        let names: Vec<&str> = self
            .steps
            .iter()
            .filter_map(|step| match step {
                Step::Part(name) => Some(name.as_str()),
                _ => None,
            })
            .collect();
        names.join(".")
    }
}

impl From<&str> for Field {
    fn from(path: &str) -> Self {
        Self::new(path)
    }
}

impl From<String> for Field {
    fn from(path: String) -> Self {
        Self::new(path)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rendered(field: &Field) -> Result<String, QueryError> {
        let mut writer = SqlWriter::new();
        field.render(&mut writer, "fields")?;
        Ok(writer.finish().sql().to_string())
    }

    fn assert_renders(field: &Field, expected: &str) {
        assert_eq!(rendered(field).unwrap(), expected, "{field:?}");
    }

    #[test]
    fn a_list_of_fields_renders_joined_with_commas() {
        let mut writer = SqlWriter::new();
        Field::render_all(&[Field::new("a.b"), Field::new("c")], &mut writer, "fetch").unwrap();
        assert_eq!(writer.finish().sql(), "a.b, c");
    }

    #[test]
    fn an_empty_list_of_fields_fails_naming_the_clause() {
        let mut writer = SqlWriter::new();
        let error = Field::render_all(&[], &mut writer, "unset").unwrap_err();
        assert!(
            matches!(error, QueryError::EmptyList { clause: "unset" }),
            "{error:?}"
        );
    }

    fn assert_empty(field: &Field, kind: &str, input: &str) {
        match rendered(field) {
            Err(QueryError::EmptyName {
                kind: got_kind,
                input: got_input,
                clause,
            }) => {
                assert_eq!(
                    (got_kind, got_input.as_str(), clause),
                    (kind, input, "fields"),
                    "{field:?}"
                );
            }
            other => panic!("expected an empty-name error for {field:?}, got {other:?}"),
        }
    }

    #[test]
    fn the_spec_examples_render_their_text() {
        assert_renders(&Field::new("address.city"), "address.city");
        assert_renders(&Field::new("tags").all(), "tags.*");
        assert_renders(&Field::new("tags").index(0), "tags[0]");
        assert_renders(
            &Field::graph().outgoing("likes").outgoing("article"),
            "->likes->article",
        );
        // `post` is a keyword, so R-10 backticks it; the database reads both spellings alike.
        assert_renders(
            &Field::graph().outgoing("likes").outgoing("post"),
            "->likes->`post`",
        );
        assert_renders(
            &Field::graph().incoming("likes").incoming("person"),
            "<-likes<-person",
        );
        assert_renders(&Field::graph().both("knows"), "<->knows");
        assert_renders(&Field::new("friends").outgoing("likes"), "friends->likes");
    }

    #[test]
    fn a_single_name_renders_bare() {
        assert_renders(&Field::new("name"), "name");
    }

    #[test]
    fn brackets_stars_and_arrows_in_a_name_stay_part_of_one_backticked_name() {
        assert_renders(&Field::new("tags[0]"), "`tags[0]`");
        assert_renders(&Field::new("a*"), "`a*`");
        assert_renders(&Field::new("a->b"), "`a->b`");
    }

    #[test]
    fn from_parts_keeps_a_dot_inside_a_name() {
        assert_renders(&Field::from_parts(["a.b", "c"]), "`a.b`.c");
        assert_renders(
            &Field::from_parts(vec![String::from("x"), String::from("y")]),
            "x.y",
        );
    }

    #[test]
    fn keyword_and_special_parts_are_backticked_one_by_one() {
        assert_renders(&Field::new("value"), "`value`");
        assert_renders(&Field::new("value.select"), "`value`.`select`");
        assert_renders(&Field::new("a.NaN.b"), "a.`NaN`.b");
        assert_renders(&Field::new("user name.x"), "`user name`.x");
        assert_renders(&Field::new("a").part("b`c"), "a.`b\\`c`");
        assert_renders(&Field::graph().outgoing("user-archive"), "->`user-archive`");
        assert_renders(&Field::graph().incoming("select"), "<-`select`");
        assert_renders(&Field::graph().both("a b"), "<->`a b`");
    }

    #[test]
    fn indexes_render_with_their_sign() {
        assert_renders(&Field::new("tags").index(-1), "tags[-1]");
        assert_renders(
            &Field::new("tags").index(i64::MAX),
            "tags[9223372036854775807]",
        );
        assert_renders(
            &Field::new("tags").index(i64::MIN),
            "tags[-9223372036854775808]",
        );
    }

    #[test]
    fn typed_parts_combine_in_the_order_given() {
        assert_renders(
            &Field::new("friends").all().part("name").index(2),
            "friends.*.name[2]",
        );
        assert_renders(
            &Field::graph().outgoing("likes").part("title"),
            "->likes.title",
        );
        assert_renders(
            &Field::new("a").index(0).index(1).part("b").all(),
            "a[0][1].b.*",
        );
        assert_renders(
            &Field::graph()
                .incoming("wrote")
                .incoming("person")
                .outgoing("knows"),
            "<-wrote<-person->knows",
        );
        assert_renders(&Field::new("a.b").part("c"), "a.b.c");
    }

    #[test]
    fn an_empty_path_fails_naming_the_input() {
        assert_empty(&Field::new(""), "field path", "");
        assert_empty(&Field::new("a..b"), "field path", "a..b");
        assert_empty(&Field::new("a."), "field path", "a.");
        assert_empty(&Field::new(".a"), "field path", ".a");
        assert_empty(&Field::from("."), "field path", ".");
    }

    #[test]
    fn an_empty_part_fails() {
        assert_empty(&Field::new("a").part(""), "field part", "");
        assert_empty(&Field::new("a").part("").part("b"), "field part", "");
    }

    #[test]
    fn an_empty_graph_table_fails() {
        assert_empty(&Field::graph().outgoing(""), "graph table", "");
        assert_empty(&Field::new("a").incoming(""), "graph table", "");
        assert_empty(&Field::graph().both("knows").both(""), "graph table", "");
    }

    #[test]
    fn an_empty_from_parts_list_or_element_fails() {
        assert_empty(&Field::from_parts(Vec::<String>::new()), "field path", "");
        assert_empty(&Field::from_parts([""]), "field path", "");
        assert_empty(&Field::from_parts(["a", ""]), "field path", "a.");
        assert_empty(&Field::from_parts(["", "b"]), "field path", ".b");
    }

    #[test]
    fn a_path_starting_at_all_or_index_fails_naming_the_step() {
        assert_empty(&Field::graph().all(), "field path", "*");
        assert_empty(&Field::graph().index(0), "field path", "[0]");
        assert_empty(&Field::graph().index(-1).part("a"), "field path", "[-1]");
        assert_eq!(
            rendered(&Field::graph().index(0)).unwrap_err().to_string(),
            "empty part in field path `[0]` in `fields`"
        );
    }

    #[test]
    fn all_and_index_after_a_name_or_graph_step_render() {
        assert_renders(&Field::graph().part("a").all(), "a.*");
        assert_renders(&Field::graph().outgoing("likes").all(), "->likes.*");
        assert_renders(&Field::graph().outgoing("likes").index(0), "->likes[0]");
    }

    #[test]
    fn a_graph_start_without_steps_fails_as_an_empty_path() {
        assert_empty(&Field::graph(), "field path", "");
    }

    #[test]
    fn the_first_empty_input_is_the_one_reported() {
        assert_empty(&Field::new("a..b").part(""), "field path", "a..b");
        assert_empty(&Field::new("a").outgoing("").part(""), "graph table", "");
    }

    #[test]
    fn the_error_names_the_clause_it_was_given() {
        let mut writer = SqlWriter::new();
        let error = Field::new("").render(&mut writer, "omit").unwrap_err();
        assert_eq!(error.to_string(), "empty field path in `omit`");
        let error = Field::new("a..b").render(&mut writer, "split").unwrap_err();
        assert_eq!(
            error.to_string(),
            "empty part in field path `a..b` in `split`"
        );
    }

    #[test]
    fn string_conversions_render_as_new() {
        let expected = rendered(&Field::new("a.b")).unwrap();
        assert_eq!(rendered(&Field::from("a.b")).unwrap(), expected);
        assert_eq!(
            rendered(&Field::from(String::from("a.b"))).unwrap(),
            expected
        );
        let field: Field = "a.b".into();
        assert_eq!(rendered(&field).unwrap(), expected);
        assert_eq!(
            rendered(&Field::new("a").part("b")).unwrap(),
            expected,
            "part adds the same step as a dot"
        );
    }

    #[test]
    fn filtered_graph_steps_render_in_parentheses_and_bind_their_values() {
        let field = Field::graph()
            .outgoing(
                GraphStep::from("manages").condition(crate::query::Expr::field("role").eq("owner")),
            )
            .outgoing("profile")
            .part("username");
        let mut writer = SqlWriter::new();
        field.render(&mut writer, "fields").unwrap();
        let query = writer.finish();
        assert_eq!(
            query.sql(),
            "->(manages WHERE role = $qb_0)->profile.username"
        );
        assert_eq!(query.variables().len(), 1);
        assert_renders(&Field::graph().outgoing(GraphStep::any()), "->?");
        assert_renders(
            &Field::graph()
                .incoming(GraphStep::tables(["a", "b"]))
                .incoming("person"),
            "<-(a, b)<-person",
        );
        assert_renders(
            &Field::graph().both(GraphStep::from("k").limit(1)),
            "<->(k LIMIT 1)",
        );
        assert_renders(
            &Field::new("friends").outgoing(GraphStep::from("likes").alias("l")),
            "friends->(likes AS l)",
        );
    }

    #[test]
    fn a_graph_step_error_fails_the_path() {
        let error =
            rendered(&Field::graph().outgoing(GraphStep::tables(Vec::<&str>::new()))).unwrap_err();
        assert!(
            matches!(
                error,
                QueryError::EmptyList {
                    clause: "graph step"
                }
            ),
            "{error:?}"
        );
        assert_empty(
            &Field::graph().outgoing(GraphStep::tables(["a", ""])),
            "graph table",
            "",
        );
        let error = rendered(&Field::graph().outgoing(GraphStep::from("t").alias(""))).unwrap_err();
        assert!(
            matches!(error, QueryError::EmptyAlias { clause: "fields" }),
            "{error:?}"
        );
    }

    #[test]
    fn rendering_binds_no_variables() {
        let mut writer = SqlWriter::new();
        Field::new("a.b")
            .index(1)
            .outgoing("t")
            .render(&mut writer, "fields")
            .unwrap();
        assert!(writer.finish().variables().is_empty());
    }
}
