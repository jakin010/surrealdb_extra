use std::time::Duration;

use surrealdb::Surreal;
use surrealdb::engine::local::{Db, Mem};
use surrealdb_extra::query::{
    DataState, Expr, Field, Query, Raw, Returning, Select, Selection, Target, Update,
};
use surrealdb_extra::types::{Array, RecordId, RecordIdKeyRange, SurrealValue, Value, object};

use crate::embedded_db::{
    TestResult, assert_variables, count, fetch, fresh, record, run, select_value,
};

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

fn person(key: i64) -> RecordId {
    RecordId::new("person", key)
}

fn section_6_example() -> Update<surrealdb_extra::query::Document> {
    Update::new(RecordId::new("person", RecordIdKeyRange::from(1..50)))
        .with_noindex()
        .merge(object! { settings: object! { theme: "dark" } })
        .condition(Expr::field("settings.theme").is_none())
        .returning(Returning::Diff)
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
        record(&db, person(1)).await?,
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
    assert_eq!(
        record(&db, person(1)).await?,
        object! { n: 1_i64 }.into_value()
    );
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
        record(&db, person(1)).await?,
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
        record(&db, person(1)).await?,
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
        record(&db, person(1)).await?,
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
        record(&db, person(1)).await?,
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
        .returning(Returning::value(Expr::field("name")));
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
    .returning(Returning::value(Expr::field("n")));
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
        .returning(Returning::value(Expr::field("n")));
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
        .returning(Returning::value(Expr::field("n")));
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

    let none: Vec<Value> = execute(&db, update(Returning::None)).await?.take(0)?;
    assert!(none.is_empty());
    let null: Vec<Value> = execute(&db, update(Returning::Null)).await?.take(0)?;
    assert_eq!(null, vec![Value::Null]);
    let diff: Vec<Value> = execute(&db, update(Returning::Diff)).await?.take(0)?;
    assert_eq!(diff.len(), 1);
    let before: Vec<Value> = execute(&db, update(Returning::Before)).await?.take(0)?;
    let after: Vec<Value> = execute(&db, update(Returning::After)).await?.take(0)?;
    assert_eq!(before.len(), 1);
    assert_eq!(after.len(), 1);
    let value: Vec<i64> = execute(&db, update(Returning::value(Expr::field("n"))))
        .await?
        .take(0)?;
    assert_eq!(value, vec![7]);
    let fields: Vec<Value> = execute(
        &db,
        update(Returning::fields([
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
        .returning(Returning::value(Expr::field("name")));
    let update = Update::new(person(1))
        .set("copied", nested)
        .returning(Returning::value(Expr::field("copied")));
    assert_eq!(
        update.clone().build()?.sql(),
        "UPDATE $qb_0 SET copied = (UPDATE $qb_1 SET name = $qb_2 RETURN VALUE name) \
         RETURN VALUE copied"
    );
    let copied: Vec<Vec<String>> = execute(&db, update).await?.take(0)?;
    assert_eq!(copied, vec![vec!["Two".to_string()]]);
    Ok(())
}

/// Persons 1 to 3 (1 and 3 banned), posts 1 to 4 (authors 1, 2, 3, 1) and
/// comments 1 to 5 (on posts 1, 2, 3, 4, 2).
const BLOG_SEED: &str = "
    CREATE person:1 SET banned = true;
    CREATE person:2 SET banned = false;
    CREATE person:3 SET banned = true;
    CREATE post:1 SET author = person:1;
    CREATE post:2 SET author = person:2;
    CREATE post:3 SET author = person:3;
    CREATE post:4 SET author = person:1;
    CREATE comment:1 SET post = post:1;
    CREATE comment:2 SET post = post:2;
    CREATE comment:3 SET post = post:3;
    CREATE comment:4 SET post = post:4;
    CREATE comment:5 SET post = post:2;";

#[test]
fn an_update_where_with_a_subquery_two_deep_changes_only_the_comments_of_banned_authors() {
    run(async {
        let db = fresh().await?;
        db.query(BLOG_SEED).await?.check()?;
        let banned = Select::value(Expr::field("id"))
            .from("person")
            .condition(Expr::field("banned").eq(true));
        let posts = Select::value(Expr::field("id"))
            .from("post")
            .condition(Expr::field("author").is_in(banned));
        let query = Update::new("comment")
            .set("hidden", true)
            .condition(Expr::field("post").is_in(posts))
            .returning(Returning::value(Expr::field("id")))
            .build()?;
        assert_eq!(
            query.sql(),
            "UPDATE `comment` SET hidden = $qb_0 WHERE `post` IN (SELECT VALUE id FROM `post` \
             WHERE author IN (SELECT VALUE id FROM person WHERE banned = $qb_1)) \
             RETURN VALUE id"
        );
        assert_eq!(query.variables().len(), 2);
        assert_eq!(query.variables().get("qb_0"), Some(&true.into_value()));
        assert_eq!(query.variables().get("qb_1"), Some(&true.into_value()));

        let mut changed: Vec<RecordId> = fetch(&db, query).await?;
        changed.sort();
        let comment = |key: i64| RecordId::new("comment", key);
        assert_eq!(changed, vec![comment(1), comment(3), comment(4)]);
        let hidden: Vec<RecordId> = select_value(
            &db,
            "SELECT VALUE id FROM comment WHERE hidden = true ORDER BY id",
        )
        .await?;
        assert_eq!(hidden, vec![comment(1), comment(3), comment(4)]);
        let untouched: Vec<RecordId> = select_value(
            &db,
            "SELECT VALUE id FROM comment WHERE hidden IS NONE ORDER BY id",
        )
        .await?;
        assert_eq!(untouched, vec![comment(2), comment(5)]);
        Ok(())
    });
}

/// Person 1 is young, 2 is banned and never seen, 3 is banned and seen, 4
/// is active and never seen, 5 is young, banned and never seen.
const STATUS_SEED: &str = "
    CREATE person:1 SET name = 'ann', age = 10, status = 'active', last_seen = d'2026-01-01T00:00:00Z';
    CREATE person:2 SET name = 'bob', age = 30, status = 'banned';
    CREATE person:3 SET name = 'cid', age = 30, status = 'banned', last_seen = d'2026-01-01T00:00:00Z';
    CREATE person:4 SET name = 'dan', age = 40, status = 'active';
    CREATE person:5 SET name = 'eve', age = 15, status = 'banned';";

fn no_arguments() -> Vec<Expr> {
    Vec::new()
}

#[test]
fn functions_in_set_and_where_with_or_over_and_change_exactly_the_matching_rows() {
    run(async {
        let db = fresh().await?;
        db.query(STATUS_SEED).await?.check()?;
        let query = Update::new("person")
            .set("updated_at", Expr::function("time::now", no_arguments()))
            .set(
                "name",
                Expr::function("string::uppercase", [Expr::field("name")]),
            )
            .condition(
                Expr::field("age").lt(18_i64).or(Expr::field("status")
                    .eq("banned")
                    .and(Expr::field("last_seen").is_none())),
            )
            .returning(Returning::value(Expr::field("id")))
            .build()?;
        assert_eq!(
            query.sql(),
            "UPDATE person SET updated_at = time::now(), name = string::uppercase(name) \
             WHERE age < $qb_0 OR status = $qb_1 AND last_seen IS NONE RETURN VALUE id"
        );
        assert_eq!(query.variables().len(), 2);
        assert_eq!(query.variables().get("qb_0"), Some(&18_i64.into_value()));
        assert_eq!(query.variables().get("qb_1"), Some(&"banned".into_value()));

        let mut changed: Vec<RecordId> = fetch(&db, query).await?;
        changed.sort();
        assert_eq!(changed, vec![person(1), person(2), person(5)]);
        let names: Vec<String> =
            select_value(&db, "SELECT VALUE name FROM person ORDER BY id").await?;
        assert_eq!(names, vec!["ANN", "BOB", "cid", "dan", "EVE"]);
        let stamped: Vec<RecordId> = select_value(
            &db,
            "SELECT VALUE id FROM person WHERE updated_at IS NOT NONE AND updated_at <= time::now() ORDER BY id",
        )
        .await?;
        assert_eq!(stamped, vec![person(1), person(2), person(5)]);
        let unstamped: Vec<RecordId> = select_value(
            &db,
            "SELECT VALUE id FROM person WHERE updated_at IS NONE ORDER BY id",
        )
        .await?;
        assert_eq!(unstamped, vec![person(3), person(4)]);
        Ok(())
    });
}

#[test]
fn an_or_inside_an_and_renders_in_parentheses_and_changes_exactly_the_matching_rows() {
    run(async {
        let db = fresh().await?;
        db.query(STATUS_SEED).await?.check()?;
        let query = Update::new("person")
            .set(
                "name",
                Expr::function("string::uppercase", [Expr::field("name")]),
            )
            .condition(
                Expr::field("age")
                    .lt(18_i64)
                    .or(Expr::field("status").eq("banned"))
                    .and(Expr::function("type::is_none", [Expr::field("last_seen")])),
            )
            .returning(Returning::value(Expr::field("id")))
            .build()?;
        assert_eq!(
            query.sql(),
            "UPDATE person SET name = string::uppercase(name) \
             WHERE (age < $qb_0 OR status = $qb_1) AND type::is_none(last_seen) \
             RETURN VALUE id"
        );
        assert_eq!(query.variables().len(), 2);
        assert_eq!(query.variables().get("qb_0"), Some(&18_i64.into_value()));
        assert_eq!(query.variables().get("qb_1"), Some(&"banned".into_value()));

        let mut changed: Vec<RecordId> = fetch(&db, query).await?;
        changed.sort();
        assert_eq!(changed, vec![person(2), person(5)]);
        let names: Vec<String> =
            select_value(&db, "SELECT VALUE name FROM person ORDER BY id").await?;
        assert_eq!(names, vec!["ann", "BOB", "cid", "dan", "EVE"]);
        Ok(())
    });
}

#[test]
fn a_set_with_a_correlated_subquery_stores_each_persons_own_order_count() {
    run(async {
        let db = fresh().await?;
        db.query(
            "CREATE person:1, person:2, person:3;
             CREATE order:1 SET customer = person:2;
             CREATE order:2 SET customer = person:3;
             CREATE order:3 SET customer = person:3;",
        )
        .await?
        .check()?;
        let orders = Select::all()
            .from("order")
            .condition(Expr::field("customer").eq(Expr::param("parent").part("id")));
        let query = Update::new("person")
            .set("orders", Expr::function("count", [orders]))
            .returning(Returning::value(Expr::field("orders")))
            .build()?;
        assert_eq!(
            query.sql(),
            "UPDATE person SET orders = count((SELECT * FROM `order` \
             WHERE customer = $parent.id)) RETURN VALUE orders"
        );
        assert_variables(&query, &[]);

        let mut returned: Vec<i64> = fetch(&db, query).await?;
        returned.sort_unstable();
        assert_eq!(returned, vec![0, 1, 2]);
        let stored: Vec<i64> =
            select_value(&db, "SELECT VALUE orders FROM person ORDER BY id").await?;
        assert_eq!(stored, vec![0, 1, 2]);
        Ok(())
    });
}

#[test]
fn an_explained_update_with_index_gives_a_plan_naming_the_index_and_changes_nothing() {
    run(async {
        let db = seeded().await?;
        db.query("DEFINE INDEX idx_n ON person FIELDS n")
            .await?
            .check()?;
        let query = Update::new("person")
            .with_index(["idx_n"])
            .set("big", true)
            .condition(Expr::field("n").eq(5_i64))
            .explain()
            .build()?;
        assert_eq!(
            query.sql(),
            "UPDATE person WITH INDEX idx_n SET big = $qb_0 WHERE n = $qb_1 EXPLAIN"
        );
        assert_variables(&query, &[true.into_value(), 5_i64.into_value()]);

        let plan: Value = fetch(&db, query).await?;
        assert!(format!("{plan:?}").contains("idx_n"), "{plan:?}");
        let changed: Vec<Value> =
            select_value(&db, "SELECT * FROM person WHERE big IS NOT NONE").await?;
        assert_eq!(changed, Vec::<Value>::new());
        assert_eq!(count(&db, "person").await?, 60);
        assert_eq!(
            record(&db, person(5)).await?,
            object! { n: 5_i64, name: "p5", tags: ["a"] }.into_value()
        );
        Ok(())
    });
}

#[test]
fn merge_with_an_object_expression_computes_from_the_record() {
    run(async {
        let db = seeded().await?;
        let update = Update::new(person(1)).merge(Expr::object([("n", Expr::field("n") + 10)]));
        let query = update.clone().build()?;
        assert_eq!(query.sql(), "UPDATE $qb_0 MERGE { n: n + $qb_1 }");
        assert_variables(&query, &[person(1).into_value(), 10_i64.into_value()]);
        execute(&db, update).await?;
        assert_eq!(
            record(&db, person(1)).await?,
            object! { n: 11_i64, name: "p1", tags: ["a"] }.into_value()
        );
        Ok(())
    });
}

#[test]
fn each_document_method_takes_an_expression() {
    run(async {
        let db = seeded().await?;
        let name = Expr::field("name") + "!";
        let content = Update::new(person(1)).content(Expr::object([("name", name.clone())]));
        assert_eq!(
            content.clone().build()?.sql(),
            "UPDATE $qb_0 CONTENT { name: name + $qb_1 }"
        );
        execute(&db, content).await?;
        assert_eq!(
            record(&db, person(1)).await?,
            object! { name: "p1!" }.into_value()
        );

        let replace = Update::new(person(2)).replace(Expr::object([("name", name)]));
        assert_eq!(
            replace.clone().build()?.sql(),
            "UPDATE $qb_0 REPLACE { name: name + $qb_1 }"
        );
        execute(&db, replace).await?;
        assert_eq!(
            record(&db, person(2)).await?,
            object! { name: "p2!" }.into_value()
        );

        let operation = Expr::object([
            ("op", Expr::value("replace")),
            ("path", Expr::value("/name")),
            (
                "value",
                Expr::function("string::uppercase", [Expr::field("name")]),
            ),
        ]);
        let patch = Update::new(person(3)).patch(Expr::array([operation]));
        assert_eq!(
            patch.clone().build()?.sql(),
            "UPDATE $qb_0 PATCH [{ op: $qb_1, path: $qb_2, value: string::uppercase(name) }]"
        );
        execute(&db, patch).await?;
        assert_eq!(
            record(&db, person(3)).await?,
            object! { n: 3_i64, name: "P3", tags: ["a"] }.into_value()
        );
        Ok(())
    });
}

#[test]
fn content_with_a_field_replaces_the_record_with_that_field_and_merge_merges_it() {
    run(async {
        let db = seeded().await?;
        db.query("UPDATE person:1, person:2 SET sub = { n: 5, x: 'y' }")
            .await?
            .check()?;
        let content = Update::new(person(1)).content(Field::new("sub"));
        assert_eq!(content.clone().build()?.sql(), "UPDATE $qb_0 CONTENT sub");
        execute(&db, content).await?;
        assert_eq!(
            record(&db, person(1)).await?,
            object! { n: 5_i64, x: "y" }.into_value()
        );

        let merge = Update::new(person(2)).merge(Field::new("sub"));
        assert_eq!(merge.clone().build()?.sql(), "UPDATE $qb_0 MERGE sub");
        execute(&db, merge).await?;
        assert_eq!(
            record(&db, person(2)).await?,
            object! { n: 5_i64, name: "p2", sub: object! { n: 5_i64, x: "y" }, tags: ["a"], x: "y" }
                .into_value()
        );
        Ok(())
    });
}

#[test]
fn merge_with_a_subquery_merges_its_result() {
    run(async {
        let db = seeded().await?;
        let document = Select::value(Expr::object([("m", Expr::field("n"))])).from_only(person(1));
        let update = Update::new(person(1)).merge(document);
        assert_eq!(
            update.clone().build()?.sql(),
            "UPDATE $qb_0 MERGE (SELECT VALUE { m: n } FROM ONLY $qb_1)"
        );
        execute(&db, update).await?;
        assert_eq!(
            record(&db, person(1)).await?,
            object! { m: 1_i64, n: 1_i64, name: "p1", tags: ["a"] }.into_value()
        );
        Ok(())
    });
}

#[test]
fn a_raw_document_renders_as_written_with_its_binding_and_runs() {
    run(async {
        let db = seeded().await?;
        let update =
            Update::new(person(1)).merge(Raw::new("{ bonus: $amount * 2 }").bind("amount", 4));
        let query = update.clone().build()?;
        assert_eq!(query.sql(), "UPDATE $qb_0 MERGE { bonus: $amount * 2 }");
        assert_eq!(query.variables().get("amount"), Some(&4_i64.into_value()));
        execute(&db, update).await?;
        assert_eq!(
            record(&db, person(1)).await?,
            object! { bonus: 8_i64, n: 1_i64, name: "p1", tags: ["a"] }.into_value()
        );
        Ok(())
    });
}

#[test]
fn a_function_call_as_the_whole_document_runs() {
    run(async {
        let db = seeded().await?;
        let document = Expr::function(
            "object::from_entries",
            [Expr::array([Expr::array([
                Expr::value("extra"),
                Expr::field("n") + 1,
            ])])],
        );
        let update = Update::new(person(1)).merge(document);
        assert_eq!(
            update.clone().build()?.sql(),
            "UPDATE $qb_0 MERGE object::from_entries([[$qb_1, n + $qb_2]])"
        );
        execute(&db, update).await?;
        assert_eq!(
            record(&db, person(1)).await?,
            object! { extra: 2_i64, n: 1_i64, name: "p1", tags: ["a"] }.into_value()
        );
        Ok(())
    });
}
