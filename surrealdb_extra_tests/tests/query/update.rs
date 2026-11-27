use std::time::Duration;

use surrealdb::Surreal;
use surrealdb::engine::local::{Db, Mem};
use surrealdb_extra::query::{DataState, Expr, Query, Return, Selection, Target, Update};
use surrealdb_extra::types::{Array, RecordId, RecordIdKeyRange, SurrealValue, Value, object};

use crate::embedded_db::{TestResult, run};

/// A fresh database with `person:1` to `person:60`, each with `n` equal
/// to its key, `tags: ["a"]` and `name: "p<key>"`.
async fn seeded() -> Result<Surreal<Db>, surrealdb::Error> {
    let db = Surreal::new::<Mem>(()).await?;
    db.use_ns("t").use_db("t").await?;
    db.query(
        "FOR $key IN 1..=60 { CREATE type::record('person', $key) \
         SET n = $key, tags = ['a'], name = 'p' + <string> $key };",
    )
    .await?
    .check()?;
    Ok(db)
}

async fn execute<D: DataState>(
    db: &Surreal<Db>, update: Update<D>,
) -> Result<surrealdb::IndexedResults, Box<dyn std::error::Error + Send + Sync>> {
    let (sql, variables) = update.build()?.into_parts();
    Ok(db.query(sql).bind(variables).await?.check()?)
}

async fn record(db: &Surreal<Db>, key: i64) -> Result<Value, surrealdb::Error> {
    let mut response = db
        .query("SELECT * OMIT id FROM ONLY $record")
        .bind(("record", RecordId::new("person", key)))
        .await?;
    response.take(0)
}

fn person(key: i64) -> RecordId {
    RecordId::new("person", key)
}

fn section_6_example() -> Update<surrealdb_extra::query::Document> {
    Update::new(RecordId::new("person", RecordIdKeyRange::from(1..50)))
        .with_noindex()
        .merge(object! { settings: object! { theme: "dark" } })
        .condition(Expr::field("settings.theme").is_none())
        .returning(Return::Diff)
        .timeout(Duration::from_secs(10))
}

#[test]
fn the_section_6_example_renders_its_exact_sql_and_two_variables() {
    let query = section_6_example().explain().build().unwrap();
    assert_eq!(
        query.sql(),
        "UPDATE $qb_0 WITH NOINDEX MERGE $qb_1 WHERE settings.theme IS NONE \
         RETURN DIFF TIMEOUT 10s EXPLAIN"
    );
    let variables = query.variables();
    assert_eq!(variables.len(), 2);
    assert_eq!(
        variables.get("qb_0"),
        Some(&RecordId::new("person", RecordIdKeyRange::from(1..50)).into_value())
    );
    assert_eq!(
        variables.get("qb_1"),
        Some(&object! { settings: object! { theme: "dark" } }.into_value())
    );
}

#[test]
fn a_range_update_changes_only_records_1_to_49() {
    run(a_range_update_changes_only_records_1_to_49_impl());
}

async fn a_range_update_changes_only_records_1_to_49_impl() -> TestResult {
    let db = seeded().await?;
    let mut response = execute(&db, section_6_example()).await?;
    let diffs: Vec<Value> = response.take(0)?;
    assert_eq!(diffs.len(), 49);
    let mut changed: Vec<i64> = db
        .query("SELECT VALUE n FROM person WHERE settings.theme = 'dark'")
        .await?
        .take(0)?;
    changed.sort_unstable();
    assert_eq!(changed, (1..50).collect::<Vec<i64>>());
    Ok(())
}

#[test]
fn set_with_all_four_operators_runs() {
    run(set_with_all_four_operators_runs_impl());
}

async fn set_with_all_four_operators_runs_impl() -> TestResult {
    let db = seeded().await?;
    let update = Update::new(person(1))
        .set("name", "Tobie")
        .set_add("tags", "b")
        .set_subtract("n", 1_i64)
        .set_add_unique("tags", "a")
        .set("nickname", Expr::none());
    assert_eq!(
        update.clone().build()?.sql(),
        "UPDATE $qb_0 SET name = $qb_1, tags += $qb_2, n -= $qb_3, tags +?= $qb_4, \
         nickname = NONE"
    );
    execute(&db, update).await?;
    assert_eq!(
        record(&db, 1).await?,
        object! { n: 0_i64, name: "Tobie", tags: ["a", "b"] }.into_value()
    );
    Ok(())
}

#[test]
fn unset_over_two_calls_runs() {
    run(unset_over_two_calls_runs_impl());
}

async fn unset_over_two_calls_runs_impl() -> TestResult {
    let db = seeded().await?;
    let update = Update::new(person(1)).unset(["tags"]).unset(["name"]);
    assert_eq!(
        update.clone().build()?.sql(),
        "UPDATE $qb_0 UNSET tags, name"
    );
    execute(&db, update).await?;
    assert_eq!(record(&db, 1).await?, object! { n: 1_i64 }.into_value());
    Ok(())
}

#[test]
fn content_replaces_the_record() {
    run(content_replaces_the_record_impl());
}

async fn content_replaces_the_record_impl() -> TestResult {
    let db = seeded().await?;
    let update = Update::new(person(1)).content(object! { name: "Tobie" });
    assert_eq!(update.clone().build()?.sql(), "UPDATE $qb_0 CONTENT $qb_1");
    execute(&db, update).await?;
    assert_eq!(
        record(&db, 1).await?,
        object! { name: "Tobie" }.into_value()
    );
    Ok(())
}

#[test]
fn merge_keeps_the_other_fields() {
    run(merge_keeps_the_other_fields_impl());
}

async fn merge_keeps_the_other_fields_impl() -> TestResult {
    let db = seeded().await?;
    let update = Update::new(person(1)).merge(object! { name: "Tobie" });
    assert_eq!(update.clone().build()?.sql(), "UPDATE $qb_0 MERGE $qb_1");
    execute(&db, update).await?;
    assert_eq!(
        record(&db, 1).await?,
        object! { n: 1_i64, name: "Tobie", tags: ["a"] }.into_value()
    );
    Ok(())
}

#[test]
fn patch_applies_the_operations() {
    run(patch_applies_the_operations_impl());
}

async fn patch_applies_the_operations_impl() -> TestResult {
    let db = seeded().await?;
    let mut operations = Array::new();
    operations.push(object! { op: "replace", path: "/name", value: "Tobie" }.into_value());
    operations.push(object! { op: "remove", path: "/tags" }.into_value());
    let update = Update::new(person(1)).patch(operations);
    assert_eq!(update.clone().build()?.sql(), "UPDATE $qb_0 PATCH $qb_1");
    execute(&db, update).await?;
    assert_eq!(
        record(&db, 1).await?,
        object! { n: 1_i64, name: "Tobie" }.into_value()
    );
    Ok(())
}

#[test]
fn replace_replaces_the_record() {
    run(replace_replaces_the_record_impl());
}

async fn replace_replaces_the_record_impl() -> TestResult {
    let db = seeded().await?;
    let update = Update::new(person(1)).replace(object! { name: "Tobie" });
    assert_eq!(update.clone().build()?.sql(), "UPDATE $qb_0 REPLACE $qb_1");
    execute(&db, update).await?;
    assert_eq!(
        record(&db, 1).await?,
        object! { name: "Tobie" }.into_value()
    );
    Ok(())
}

#[test]
fn an_update_without_data_builds_and_runs() {
    run(an_update_without_data_builds_and_runs_impl());
}

async fn an_update_without_data_builds_and_runs_impl() -> TestResult {
    let db = seeded().await?;
    let update = Update::new("person");
    assert_eq!(update.clone().build()?.sql(), "UPDATE person");
    let rows: Vec<Value> = execute(&db, update).await?.take(0)?;
    assert_eq!(rows.len(), 60);
    Ok(())
}

#[test]
fn only_returns_one_record() {
    run(only_returns_one_record_impl());
}

async fn only_returns_one_record_impl() -> TestResult {
    let db = seeded().await?;
    let update = Update::new(person(2))
        .only()
        .set("name", "Two")
        .returning(Return::value(Expr::field("name")));
    assert_eq!(
        update.clone().build()?.sql(),
        "UPDATE ONLY $qb_0 SET name = $qb_1 RETURN VALUE name"
    );
    let name: Option<String> = execute(&db, update).await?.take(0)?;
    assert_eq!(name.as_deref(), Some("Two"));
    Ok(())
}

#[test]
fn several_targets_update_each_one() {
    run(several_targets_update_each_one_impl());
}

async fn several_targets_update_each_one_impl() -> TestResult {
    let db = seeded().await?;
    db.query("CREATE `user-archive`:1 SET n = 100")
        .await?
        .check()?;
    let update = Update::new([
        Target::from(person(1)),
        Target::from("user-archive"),
        Target::from(person(3)),
    ])
    .set("marked", true)
    .returning(Return::value(Expr::field("n")));
    assert_eq!(
        update.clone().build()?.sql(),
        "UPDATE $qb_0, `user-archive`, $qb_1 SET marked = $qb_2 RETURN VALUE n"
    );
    let mut values: Vec<i64> = execute(&db, update).await?.take(0)?;
    values.sort_unstable();
    assert_eq!(values, vec![1, 3, 100]);
    Ok(())
}

#[test]
fn with_index_with_noindex_and_where_run() {
    run(with_index_with_noindex_and_where_run_impl());
}

async fn with_index_with_noindex_and_where_run_impl() -> TestResult {
    let db = seeded().await?;
    db.query("DEFINE INDEX idx_n ON person FIELDS n")
        .await?
        .check()?;
    let update = Update::new("person")
        .with_index(["idx_n"])
        .set("big", true)
        .condition(Expr::field("n").gt(55_i64))
        .returning(Return::value(Expr::field("n")));
    assert_eq!(
        update.clone().build()?.sql(),
        "UPDATE person WITH INDEX idx_n SET big = $qb_0 WHERE n > $qb_1 RETURN VALUE n"
    );
    let mut values: Vec<i64> = execute(&db, update).await?.take(0)?;
    values.sort_unstable();
    assert_eq!(values, vec![56, 57, 58, 59, 60]);

    let update = Update::new("person")
        .with_noindex()
        .set("small", true)
        .condition(Expr::field("n").lt(3_i64))
        .returning(Return::value(Expr::field("n")));
    assert_eq!(
        update.clone().build()?.sql(),
        "UPDATE person WITH NOINDEX SET small = $qb_0 WHERE n < $qb_1 RETURN VALUE n"
    );
    let mut values: Vec<i64> = execute(&db, update).await?.take(0)?;
    values.sort_unstable();
    assert_eq!(values, vec![1, 2]);
    Ok(())
}

#[test]
fn each_return_form_runs() {
    run(each_return_form_runs_impl());
}

async fn each_return_form_runs_impl() -> TestResult {
    let db = seeded().await?;
    let update = |returning| {
        Update::new(person(1))
            .set_add("n", 1_i64)
            .returning(returning)
    };

    let none: Vec<Value> = execute(&db, update(Return::None)).await?.take(0)?;
    assert!(none.is_empty());
    let null: Vec<Value> = execute(&db, update(Return::Null)).await?.take(0)?;
    assert_eq!(null, vec![Value::Null]);
    let diff: Vec<Value> = execute(&db, update(Return::Diff)).await?.take(0)?;
    assert_eq!(diff.len(), 1);
    let before: Vec<Value> = execute(&db, update(Return::Before)).await?.take(0)?;
    let after: Vec<Value> = execute(&db, update(Return::After)).await?.take(0)?;
    assert_eq!(before.len(), 1);
    assert_eq!(after.len(), 1);
    let value: Vec<i64> = execute(&db, update(Return::value(Expr::field("n"))))
        .await?
        .take(0)?;
    assert_eq!(value, vec![7]);
    let fields: Vec<Value> = execute(
        &db,
        update(Return::fields([
            Selection::field("n").alias("count"),
            Selection::field("name"),
        ])),
    )
    .await?
    .take(0)?;
    assert_eq!(
        fields,
        vec![object! { count: 8_i64, name: "p1" }.into_value()]
    );
    Ok(())
}

#[test]
fn timeout_and_explain_run() {
    run(timeout_and_explain_run_impl());
}

async fn timeout_and_explain_run_impl() -> TestResult {
    let db = seeded().await?;
    let cases: [(Update<_>, &str); 3] = [
        (
            Update::new("person")
                .set("seen", true)
                .timeout(Duration::from_secs(5)),
            "UPDATE person SET seen = $qb_0 TIMEOUT 5s",
        ),
        (
            Update::new("person").set("seen", true).explain(),
            "UPDATE person SET seen = $qb_0 EXPLAIN",
        ),
        (
            Update::new("person").set("seen", true).explain_full(),
            "UPDATE person SET seen = $qb_0 EXPLAIN FULL",
        ),
    ];
    for (update, expected) in cases {
        let query: Query = update.clone().build()?;
        assert_eq!(query.sql(), expected);
        let rows: Value = execute(&db, update).await?.take(0)?;
        assert!(!rows.is_none(), "{expected}");
    }
    Ok(())
}

#[test]
fn a_nested_update_runs_as_a_value() {
    run(a_nested_update_runs_as_a_value_impl());
}

async fn a_nested_update_runs_as_a_value_impl() -> TestResult {
    let db = seeded().await?;
    let nested = Update::new(person(2))
        .set("name", "Two")
        .returning(Return::value(Expr::field("name")));
    let update = Update::new(person(1))
        .set("copied", nested)
        .returning(Return::value(Expr::field("copied")));
    assert_eq!(
        update.clone().build()?.sql(),
        "UPDATE $qb_0 SET copied = (UPDATE $qb_1 SET name = $qb_2 RETURN VALUE name) \
         RETURN VALUE copied"
    );
    let copied: Vec<Vec<String>> = execute(&db, update).await?.take(0)?;
    assert_eq!(copied, vec![vec!["Two".to_string()]]);
    Ok(())
}
