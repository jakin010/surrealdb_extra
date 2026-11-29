use crate::query::clause::Assignment;
use crate::query::sql_writer::SqlWriter;
use crate::query::{Expr, Field, IntoExpr, QueryError};

/// The data clause of `UPDATE`, `UPSERT` and `RELATE`: none, `SET ..`,
/// `UNSET ..` or one document clause. The builders' typestate decides
/// which forms a statement may take; this type holds only what renders.
#[derive(Clone, Debug, Default)]
pub(crate) enum Data {
    #[default]
    None,
    Set(Vec<Assignment>),
    Unset(Vec<Field>),
    Document {
        kind: DocumentKind,
        value: Expr,
    },
}

#[derive(Clone, Copy, Debug)]
pub(crate) enum DocumentKind {
    Content,
    Merge,
    Patch,
    Replace,
}

impl Data {
    /// `CONTENT document`: a value bound as one variable, an expression in
    /// place.
    pub(crate) fn content(document: impl IntoExpr) -> Self {
        Self::document(DocumentKind::Content, document)
    }

    /// `MERGE document`: a value bound as one variable, an expression in
    /// place.
    pub(crate) fn merge(document: impl IntoExpr) -> Self {
        Self::document(DocumentKind::Merge, document)
    }

    /// `PATCH operations`: a value bound as one variable, an expression in
    /// place.
    pub(crate) fn patch(operations: impl IntoExpr) -> Self {
        Self::document(DocumentKind::Patch, operations)
    }

    /// `REPLACE document`: a value bound as one variable, an expression in
    /// place.
    pub(crate) fn replace(document: impl IntoExpr) -> Self {
        Self::document(DocumentKind::Replace, document)
    }

    /// Adds the assignment to the `SET` clause, starting one in place of
    /// any other form.
    pub(crate) fn assign(&mut self, assignment: Assignment) {
        match self {
            Self::Set(assignments) => assignments.push(assignment),
            _ => *self = Self::Set(vec![assignment]),
        }
    }

    /// Adds the fields to the `UNSET` clause, starting one in place of any
    /// other form.
    pub(crate) fn unset<I>(&mut self, fields: I)
    where
        I: IntoIterator,
        I::Item: Into<Field>,
    {
        let fields = fields.into_iter().map(Into::into);
        match self {
            Self::Unset(unset) => unset.extend(fields),
            _ => *self = Self::Unset(fields.collect()),
        }
    }

    /// Writes the clause with a leading space, or nothing for `None`.
    pub(crate) fn render(&self, writer: &mut SqlWriter) -> Result<(), QueryError> {
        match self {
            Self::None => {}
            Self::Set(assignments) => {
                writer.push_str(" SET ");
                Assignment::render_all(assignments, writer, "set")?;
            }
            Self::Unset(fields) => {
                writer.push_str(" UNSET ");
                Field::render_all(fields, writer, "unset")?;
            }
            Self::Document { kind, value } => {
                let (keyword, clause) = match kind {
                    DocumentKind::Content => (" CONTENT ", "content"),
                    DocumentKind::Merge => (" MERGE ", "merge"),
                    DocumentKind::Patch => (" PATCH ", "patch"),
                    DocumentKind::Replace => (" REPLACE ", "replace"),
                };
                writer.push_str(keyword);
                value.render_whole_value(writer, clause)?;
            }
        }
        Ok(())
    }

    fn document(kind: DocumentKind, value: impl IntoExpr) -> Self {
        Self::Document {
            kind,
            value: value.into_expr(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::query::Query;
    use crate::types::SurrealValue;
    use crate::types::{Array, Value, object};

    fn built(data: &Data) -> Result<Query, QueryError> {
        let mut writer = SqlWriter::new();
        data.render(&mut writer)?;
        Ok(writer.finish())
    }

    fn set(assignments: impl IntoIterator<Item = Assignment>) -> Data {
        let mut data = Data::None;
        for assignment in assignments {
            data.assign(assignment);
        }
        data
    }

    #[test]
    fn no_data_renders_nothing() {
        let query = built(&Data::None).unwrap();
        assert_eq!(query.sql(), "");
        assert!(query.variables().is_empty());
    }

    #[test]
    fn set_renders_each_operator() {
        let cases = [
            (Assignment::set("a", 1_i64), " SET a = $qb_0"),
            (Assignment::set_add("a", 1_i64), " SET a += $qb_0"),
            (Assignment::set_subtract("a", 1_i64), " SET a -= $qb_0"),
            (Assignment::set_add_unique("a", 1_i64), " SET a +?= $qb_0"),
        ];
        for (assignment, expected) in cases {
            let query = built(&set([assignment])).unwrap();
            assert_eq!(query.sql(), expected);
            assert_eq!(query.variables().get("qb_0"), Some(&1_i64.into_value()));
        }
    }

    #[test]
    fn several_assignments_add_to_one_set_clause() {
        let data = set([
            Assignment::set("name", "Tobie"),
            Assignment::set_add("tags", "new"),
            Assignment::set("nickname", Expr::none()),
        ]);
        let query = built(&data).unwrap();
        assert_eq!(
            query.sql(),
            " SET name = $qb_0, tags += $qb_1, nickname = NONE"
        );
        assert_eq!(query.variables().len(), 2);
    }

    #[test]
    fn an_assignment_replaces_another_form() {
        let mut data = Data::merge(object! { a: 1_i64 });
        data.assign(Assignment::set("b", 2_i64));
        assert_eq!(built(&data).unwrap().sql(), " SET b = $qb_0");
    }

    #[test]
    fn unset_with_several_fields_over_several_calls_adds_to_one_clause() {
        let mut data = Data::None;
        data.unset(["age"]);
        data.unset(["tags", "value"]);
        let query = built(&data).unwrap();
        assert_eq!(query.sql(), " UNSET age, tags, `value`");
        assert!(query.variables().is_empty());
    }

    #[test]
    fn each_document_kind_binds_the_document_as_one_variable() {
        let document = object! { name: "Tobie" };
        let cases = [
            (Data::content(document.clone()), " CONTENT $qb_0"),
            (Data::merge(document.clone()), " MERGE $qb_0"),
            (Data::replace(document.clone()), " REPLACE $qb_0"),
        ];
        for (data, expected) in cases {
            let query = built(&data).unwrap();
            assert_eq!(query.sql(), expected);
            assert_eq!(
                query.variables().get("qb_0"),
                Some(&document.clone().into_value())
            );
        }
        let mut operations = Array::new();
        operations.push(object! { op: "replace", path: "/name", value: "Jaime" }.into_value());
        let query = built(&Data::patch(operations.clone())).unwrap();
        assert_eq!(query.sql(), " PATCH $qb_0");
        assert_eq!(
            query.variables().get("qb_0"),
            Some(&operations.into_value())
        );
    }

    #[test]
    fn each_document_kind_renders_an_expression_in_place() {
        let document = Expr::object([("n", Expr::field("n") + 10_i64)]);
        let cases = [
            (Data::content(document.clone()), " CONTENT { n: n + $qb_0 }"),
            (Data::merge(document.clone()), " MERGE { n: n + $qb_0 }"),
            (Data::replace(document.clone()), " REPLACE { n: n + $qb_0 }"),
            (
                Data::patch(Expr::array([document])),
                " PATCH [{ n: n + $qb_0 }]",
            ),
        ];
        for (data, expected) in cases {
            let query = built(&data).unwrap();
            assert_eq!(query.sql(), expected);
            assert_eq!(query.variables().get("qb_0"), Some(&10_i64.into_value()));
        }
    }

    #[test]
    fn a_parameter_a_field_and_raw_text_are_documents() {
        assert_eq!(
            built(&Data::content(Expr::param("doc"))).unwrap().sql(),
            " CONTENT $doc"
        );
        assert_eq!(
            built(&Data::merge(Field::new("sub"))).unwrap().sql(),
            " MERGE sub"
        );
        let query = built(&Data::replace(crate::query::Raw::new("{ a: 1 }"))).unwrap();
        assert_eq!(query.sql(), " REPLACE { a: 1 }");
        assert!(query.variables().is_empty());
    }

    #[test]
    fn an_empty_object_document_renders_braces() {
        let query = built(&Data::content(Expr::object(Vec::<(&str, Expr)>::new()))).unwrap();
        assert_eq!(query.sql(), " CONTENT {}");
    }

    #[test]
    fn an_error_inside_a_document_names_its_clause() {
        let document = Expr::object([("a", Expr::field(""))]);
        let cases = [
            (Data::content(document.clone()), "content"),
            (Data::merge(document.clone()), "merge"),
            (Data::patch(document.clone()), "patch"),
            (Data::replace(document), "replace"),
        ];
        for (data, clause) in cases {
            assert_eq!(
                built(&data).unwrap_err().to_string(),
                format!("empty field path in `{clause}`")
            );
        }
    }

    #[test]
    fn none_and_null_documents_render_as_keywords() {
        let query = built(&Data::merge(Value::None)).unwrap();
        assert_eq!(query.sql(), " MERGE NONE");
        assert!(query.variables().is_empty());
        let query = built(&Data::content(Value::Null)).unwrap();
        assert_eq!(query.sql(), " CONTENT NULL");
        assert!(query.variables().is_empty());
    }

    #[test]
    fn errors_name_the_clause_of_each_form() {
        let error = built(&set([Assignment::set("", 1_i64)])).unwrap_err();
        assert_eq!(error.to_string(), "empty field path in `set`");
        let mut data = Data::None;
        data.unset(Vec::<&str>::new());
        assert_eq!(
            built(&data).unwrap_err(),
            QueryError::EmptyList { clause: "unset" }
        );
        let mut data = Data::None;
        data.unset(["a..b"]);
        assert_eq!(
            built(&data).unwrap_err().to_string(),
            "empty part in field path `a..b` in `unset`"
        );
    }

    #[test]
    fn debug_hides_bound_values() {
        let printed = format!("{:?}", Data::merge(object! { key: "secret" }));
        assert!(!printed.contains("secret"), "{printed}");
        let printed = format!("{:?}", set([Assignment::set("password", "secret")]));
        assert!(!printed.contains("secret"), "{printed}");
        assert!(printed.contains("password"), "{printed}");
    }
}
