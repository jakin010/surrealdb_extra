use surrealdb::types::{Duration, SurrealValue, Value};
use surrealdb_extra::query::{Batch, Expr, Query, QueryError, Raw, raw};

use crate::embedded_db::{fetch, fresh, run, select_value};

fn as_statement(fragment: Raw) -> Result<Query, QueryError> {
    Batch::new().statement(fragment).build()
}

#[test]
fn a_placeholder_binds_the_local_variable_it_names() {
    let max_age = Duration::from_secs(60);
    let query = as_statement(raw!("time::now() - {max_age}")).unwrap();
    assert_eq!(query.sql(), "time::now() - $max_age;");
    assert_eq!(query.variables().len(), 1);
    assert_eq!(
        query.variables().get("max_age"),
        Some(&Duration::from_secs(60).into_value())
    );
}

#[test]
fn named_arguments_are_bound_in_order_of_first_use() {
    let list = vec![1_i64, 2, 3];
    let query = as_statement(raw!(
        "count({items}) > {limit}",
        limit = 10_i64,
        items = list
    ))
    .unwrap();
    assert_eq!(query.sql(), "count($items) > $limit;");
    assert_eq!(query.variables().len(), 2);
    assert_eq!(
        query.variables().get("items"),
        Some(&vec![1_i64, 2, 3].into_value())
    );
    assert_eq!(query.variables().get("limit"), Some(&10_i64.into_value()));
    assert_eq!(
        format!("{:?}", raw!("{b} {a}", a = 1, b = 2)),
        format!("{:?}", Raw::new("$b $a").bind("b", 2).bind("a", 1))
    );
}

#[test]
fn a_named_argument_wins_over_a_local_of_the_same_name() {
    let name = "local";
    let query = as_statement(raw!("{name}", name = "argument")).unwrap();
    assert_eq!(
        query.variables().get("name"),
        Some(&"argument".into_value())
    );
    assert_eq!(name, "local");
}

#[test]
fn a_placeholder_used_twice_is_bound_once() {
    let x = 4_i64;
    let fragment = raw!("{x} * {x}");
    assert_eq!(
        format!("{fragment:?}"),
        r#"Raw { text: "$x * $x", bindings: {"x": <redacted>} }"#
    );
    let query = as_statement(fragment).unwrap();
    assert_eq!(query.sql(), "$x * $x;");
    assert_eq!(query.variables().len(), 1);
    assert_eq!(query.variables().get("x"), Some(&4_i64.into_value()));
}

#[test]
fn doubled_braces_render_an_object_around_a_placeholder() {
    let name = "Tobie";
    let query = as_statement(raw!("RETURN {{ name: {name}, tags: [] }}")).unwrap();
    assert_eq!(query.sql(), "RETURN { name: $name, tags: [] };");
    assert_eq!(query.variables().len(), 1);
    assert_eq!(query.variables().get("name"), Some(&"Tobie".into_value()));
}

#[test]
fn a_placeholder_inside_literal_braces_renders_braces_around_the_parameter() {
    let x = 7_i64;
    let query = as_statement(raw!("{{{x}}}")).unwrap();
    assert_eq!(query.sql(), "{$x};");
    assert_eq!(query.variables().len(), 1);
    assert_eq!(query.variables().get("x"), Some(&7_i64.into_value()));
}

#[test]
fn text_without_placeholders_binds_nothing() {
    let query = as_statement(raw!("RETURN $parent")).unwrap();
    assert_eq!(query.sql(), "RETURN $parent;");
    assert!(query.variables().is_empty());
}

#[test]
fn the_value_is_moved_and_a_clone_keeps_it() {
    let tags = vec![String::from("a")];
    let fragment = raw!("{tags}", tags = tags.clone());
    assert_eq!(tags, ["a"]);
    let owned = String::from("moved");
    let moved = raw!("{owned}");
    assert_eq!(
        as_statement(moved).unwrap().variables().get("owned"),
        Some(&"moved".into_value())
    );
    assert_eq!(
        as_statement(fragment).unwrap().variables().get("tags"),
        Some(&vec!["a"].into_value())
    );
}

#[test]
fn a_keyword_placeholder_captures_a_raw_identifier() {
    let r#type = "admin";
    let query = as_statement(raw!("{type}")).unwrap();
    assert_eq!(query.sql(), "$type;");
    assert_eq!(query.variables().get("type"), Some(&"admin".into_value()));
}

#[test]
fn the_edition_2024_keyword_gen_captures_a_raw_identifier() {
    let r#gen = 7_i64;
    let query = as_statement(raw!("{gen}")).unwrap();
    assert_eq!(query.sql(), "$gen;");
    assert_eq!(query.variables().get("gen"), Some(&7_i64.into_value()));
}

#[test]
fn a_placeholder_shared_with_a_raw_of_another_value_fails_to_build() {
    let x = 1_i64;
    let error = Batch::new()
        .statement(Expr::field("a").eq(raw!("{x}")))
        .statement(raw!("{x}", x = 2_i64))
        .build()
        .unwrap_err();
    assert!(
        matches!(error, QueryError::ConflictingBinding { .. }),
        "{error:?}"
    );
    assert!(error.to_string().contains("`x`"), "{error}");
}

#[test]
fn expanded_fragments_run_on_the_database() {
    run(async {
        let db = fresh().await?;

        let x = 6_i64;
        let product: i64 = fetch(&db, as_statement(raw!("{x} * {x}"))?).await?;
        assert_eq!(product, 36);

        let name = "Tobie";
        let document: Value = fetch(
            &db,
            as_statement(raw!("RETURN {{ name: {name}, tags: [] }}"))?,
        )
        .await?;
        let expected: Value = select_value(&db, "RETURN { name: 'Tobie', tags: [] }").await?;
        assert_eq!(document, expected);

        let block: i64 = fetch(&db, as_statement(raw!("{{{x}}}"))?).await?;
        assert_eq!(block, 6);

        let longer: bool = fetch(
            &db,
            as_statement(raw!(
                "count({items}) > {limit}",
                items = vec![1_i64, 2, 3],
                limit = 2_i64
            ))?,
        )
        .await?;
        assert!(longer);
        Ok(())
    });
}
