use std::time::Duration;

use surrealdb::Surreal;
use surrealdb::engine::local::Db;
use surrealdb_extra::query::{
    BuildOptions, Create, DataState, Expr, Raw, Relate, Returning, Select, Selection,
};
use surrealdb_extra::types::{Datetime, RecordId, SurrealValue, Table, Value, object};

use crate::embedded_db::{
    TestError, TestResult, assert_variables, fetch, fetch_with, fresh, run, select_value,
};

fn person(key: i64) -> RecordId {
    RecordId::new("person", key)
}

fn article(key: i64) -> RecordId {
    RecordId::new("article", key)
}

/// A fresh database with `person:1` to `person:3` and `article:1`.
async fn seeded() -> Result<Surreal<Db>, TestError> {
    let db = fresh().await?;
    db.query("CREATE person:1, person:2, person:3, article:1;")
        .await?
        .check()?;
    Ok(db)
}

/// The `[in, out]` of every edge in `table`, sorted.
async fn edges(db: &Surreal<Db>, table: &str) -> Result<Vec<Value>, TestError> {
    let sql = format!("SELECT VALUE [in, out] FROM {table} ORDER BY in, out");
    select_value(db, &sql).await
}

fn pair(from: RecordId, to: RecordId) -> Value {
    vec![from, to].into_value()
}

#[test]
fn the_first_section_six_example_renders_exactly_and_relates_the_records() {
    run(async {
        let db = seeded().await?;
        let now = Datetime::now();
        let query = Relate::new(person(1), "likes", article(1))
            .set("liked_at", now)
            .returning(Returning::After)
            .build()?;
        assert_eq!(
            query.sql(),
            "RELATE $qb_0->likes->$qb_1 SET liked_at = $qb_2 RETURN AFTER"
        );
        assert_variables(
            &query,
            &[
                person(1).into_value(),
                article(1).into_value(),
                now.into_value(),
            ],
        );
        let rows: Vec<Value> = Vec::from_value(fetch::<Value>(&db, query).await?)?;
        assert_eq!(rows.len(), 1);
        let Value::Object(edge) = &rows[0] else {
            return Err(format!("RETURN AFTER gave {rows:?}").into());
        };
        assert_eq!(edge.get("liked_at"), Some(&now.into_value()));
        assert_eq!(edges(&db, "likes").await?, [pair(person(1), article(1))]);
        Ok(())
    });
}

#[test]
fn the_second_section_six_example_renders_a_path_and_a_subquery_end() {
    run(async {
        let db = seeded().await?;
        let query = Relate::new(
            Expr::param("user").part("id"),
            "likes",
            Select::value(Expr::field("id")).from("article"),
        )
        .build()?;
        assert_eq!(
            query.sql(),
            "RELATE ($user.id)->likes->(SELECT VALUE id FROM article)"
        );
        assert_variables(&query, &[]);
        let user = object! { id: person(2) }.into_value();
        fetch_with::<Value>(&db, query, vec![("user", user)]).await?;
        assert_eq!(edges(&db, "likes").await?, [pair(person(2), article(1))]);
        Ok(())
    });
}

#[test]
fn the_third_section_six_example_updates_the_edge_with_the_same_id() {
    run(async {
        let db = seeded().await?;
        let relate = |weight: i64| {
            Relate::new(person(1), RecordId::new("likes", 5), article(1))
                .or_update()
                .content(object! { weight: weight })
        };
        let query = relate(1).build()?;
        assert_eq!(
            query.sql(),
            "RELATE OR UPDATE $qb_0->$qb_1->$qb_2 CONTENT $qb_3"
        );
        assert_variables(
            &query,
            &[
                person(1).into_value(),
                RecordId::new("likes", 5).into_value(),
                article(1).into_value(),
                object! { weight: 1_i64 }.into_value(),
            ],
        );
        fetch::<Value>(&db, query).await?;
        fetch::<Value>(&db, relate(2).build()?).await?;
        let weights: Vec<i64> = select_value(&db, "SELECT VALUE weight FROM likes").await?;
        assert_eq!(weights, [2]);
        let ids: Vec<RecordId> = select_value(&db, "SELECT VALUE id FROM likes").await?;
        assert_eq!(ids, [RecordId::new("likes", 5)]);
        Ok(())
    });
}

#[test]
fn bare_ends_run_and_an_array_relates_each_element() {
    run(async {
        let db = seeded().await?;
        let query =
            Relate::new(vec![person(1), person(2)], "likes", Expr::param("target")).build()?;
        assert_eq!(query.sql(), "RELATE $qb_0->likes->$target");
        fetch_with::<Value>(&db, query, vec![("target", person(3).into_value())]).await?;
        let nested = Select::value(Expr::field("id")).from(person(1));
        let query = Relate::new(nested, "follows", person(2)).build()?;
        assert_eq!(
            query.sql(),
            "RELATE (SELECT VALUE id FROM $qb_0)->follows->$qb_1"
        );
        fetch::<Value>(&db, query).await?;
        assert_eq!(
            edges(&db, "likes").await?,
            [pair(person(1), person(3)), pair(person(2), person(3))]
        );
        assert_eq!(edges(&db, "follows").await?, [pair(person(1), person(2))]);
        Ok(())
    });
}

#[test]
fn grouped_ends_run_as_surrealdb_reads_them() {
    run(async {
        let db = seeded().await?;
        let operator = Expr::param("missing").or(Expr::param("fallback"));
        let query = Relate::new(operator, "likes", Raw::new("person:2")).build()?;
        assert_eq!(
            query.sql(),
            "RELATE ($missing OR $fallback)->likes->(person:2)"
        );
        fetch_with::<Value>(&db, query, vec![("fallback", person(1).into_value())]).await?;

        let query = Relate::new(Expr::inline(person(3)), "likes", person(2)).build()?;
        assert_eq!(query.sql(), "RELATE (person:3)->likes->$qb_0");
        fetch::<Value>(&db, query).await?;

        let query = Relate::new(person(2), "likes", vec![person(1)])
            .build_with(BuildOptions::new().inline_trusted_values())?;
        assert_eq!(query.sql(), "RELATE (person:2)->likes->([person:1])");
        fetch::<Value>(&db, query).await?;

        assert_eq!(
            edges(&db, "likes").await?,
            [
                pair(person(1), person(2)),
                pair(person(2), person(1)),
                pair(person(3), person(2)),
            ]
        );
        Ok(())
    });
}

#[test]
fn a_field_or_a_none_end_renders_grouped_and_fails_at_run_time() {
    run(async {
        let db = seeded().await?;
        let query = Relate::new(Expr::field("id"), "likes", person(2)).build()?;
        assert_eq!(query.sql(), "RELATE (id)->likes->$qb_0");
        let error = fetch::<Value>(&db, query).await.unwrap_err().to_string();
        assert!(error.contains("'in' is: NONE"), "{error}");

        let query = Relate::new(person(1), "likes", Expr::none()).build()?;
        assert_eq!(query.sql(), "RELATE $qb_0->likes->(NONE)");
        let error = fetch::<Value>(&db, query).await.unwrap_err().to_string();
        assert!(error.contains("Cannot execute RELATE statement"), "{error}");

        let query = Relate::new(Expr::null(), "likes", person(2)).build()?;
        assert_eq!(query.sql(), "RELATE (NULL)->likes->$qb_0");
        let error = fetch::<Value>(&db, query).await.unwrap_err().to_string();
        assert!(error.contains("'in' is: NULL"), "{error}");
        let error = edges(&db, "likes").await.unwrap_err().to_string();
        assert!(error.contains("does not exist"), "{error}");
        Ok(())
    });
}

#[test]
fn a_bare_path_end_does_not_parse() {
    run(async {
        let db = seeded().await?;
        let error = db
            .query("LET $user = { id: person:1 }; RELATE $user.id->likes->person:2;")
            .await
            .and_then(surrealdb::IndexedResults::check)
            .err()
            .map(|error| error.to_string())
            .unwrap_or_default();
        assert!(error.contains("Parse error"), "{error}");
        Ok(())
    });
}

#[test]
fn each_edge_form_renders_and_runs() {
    run(async {
        let db = seeded().await?;
        let query = Relate::new(person(1), "likes", person(2)).build()?;
        assert_eq!(query.sql(), "RELATE $qb_0->likes->$qb_1");
        fetch::<Value>(&db, query).await?;

        let query = Relate::new(person(1), "user-likes", person(2)).build()?;
        assert_eq!(query.sql(), "RELATE $qb_0->`user-likes`->$qb_1");
        fetch::<Value>(&db, query).await?;

        let query = Relate::new(person(1), RecordId::new("likes", 9), person(3)).build()?;
        assert_eq!(query.sql(), "RELATE $qb_0->$qb_1->$qb_2");
        fetch::<Value>(&db, query).await?;

        let query = Relate::new(person(2), Expr::param("edge"), person(3)).build()?;
        assert_eq!(query.sql(), "RELATE $qb_0->$edge->$qb_1");
        fetch_with::<Value>(
            &db,
            query,
            vec![("edge", Table::from("likes").into_value())],
        )
        .await?;

        let table = Expr::function("type::table", [Expr::value("likes")]);
        let query = Relate::new(person(3), table, person(1)).build()?;
        assert_eq!(query.sql(), "RELATE $qb_0->(type::table($qb_1))->$qb_2");
        fetch::<Value>(&db, query).await?;

        assert_eq!(
            edges(&db, "likes").await?,
            [
                pair(person(1), person(2)),
                pair(person(1), person(3)),
                pair(person(2), person(3)),
                pair(person(3), person(1)),
            ]
        );
        assert_eq!(
            edges(&db, "`user-likes`").await?,
            [pair(person(1), person(2))]
        );
        let ids: Vec<RecordId> = select_value(
            &db,
            "SELECT VALUE id FROM likes WHERE out = person:3 AND in = person:1",
        )
        .await?;
        assert_eq!(ids, [RecordId::new("likes", 9)]);
        Ok(())
    });
}

#[test]
fn an_edge_parameter_holding_a_string_fails_at_run_time() {
    run(async {
        let db = seeded().await?;
        let query = Relate::new(person(1), Expr::param("edge"), person(2)).build()?;
        let error = fetch_with::<Value>(&db, query, vec![("edge", "likes".into_value())])
            .await
            .unwrap_err()
            .to_string();
        assert!(error.contains("Cannot execute RELATE statement"), "{error}");
        Ok(())
    });
}

#[test]
fn an_empty_edge_name_fails_naming_relate() {
    let error = Relate::new(person(1), "", person(2)).build().unwrap_err();
    assert_eq!(error.to_string(), "empty table name in `relate`");
}

#[test]
fn every_clause_renders_in_grammar_order_and_runs() {
    run(async {
        let db = seeded().await?;
        let query = Relate::new(person(1), RecordId::new("likes", 1), person(2))
            .timeout(Duration::from_secs(2))
            .returning(Returning::After)
            .or_update()
            .only()
            .set("weight", 1_i64)
            .set_add("tags", "a")
            .set_add_unique("tags", "a")
            .set_subtract("score", 2_i64)
            .build()?;
        assert_eq!(
            query.sql(),
            "RELATE ONLY OR UPDATE $qb_0->$qb_1->$qb_2 SET weight = $qb_3, tags += $qb_4, \
             tags +?= $qb_5, score -= $qb_6 RETURN AFTER TIMEOUT 2s"
        );
        let Value::Object(edge) = fetch::<Value>(&db, query).await? else {
            return Err("RELATE ONLY gave no single edge".into());
        };
        assert_eq!(edge.get("weight"), Some(&1_i64.into_value()));
        assert_eq!(edge.get("tags"), Some(&vec!["a"].into_value()));
        assert_eq!(edge.get("score"), Some(&(-2_i64).into_value()));
        Ok(())
    });
}

#[test]
fn only_with_an_array_end_fails_at_run_time() {
    run(async {
        let db = seeded().await?;
        let query = Relate::new(vec![person(1), person(2)], "likes", person(3))
            .only()
            .build()?;
        assert_eq!(query.sql(), "RELATE ONLY $qb_0->likes->$qb_1");
        let error = fetch::<Value>(&db, query).await.unwrap_err().to_string();
        assert!(error.contains("ONLY"), "{error}");
        Ok(())
    });
}

#[test]
fn content_sets_the_edge_fields() {
    run(async {
        let db = seeded().await?;
        let query = Relate::new(person(1), "likes", person(2))
            .content(object! { weight: 3_i64 })
            .returning(Returning::value(Expr::field("weight")))
            .build()?;
        assert_eq!(
            query.sql(),
            "RELATE $qb_0->likes->$qb_1 CONTENT $qb_2 RETURN VALUE weight"
        );
        assert_eq!(fetch::<Value>(&db, query).await?, vec![3_i64].into_value());
        Ok(())
    });
}

async fn returned<D: DataState>(
    db: &Surreal<Db>, relate: Relate<D>, returning: Returning,
) -> Result<Vec<Value>, TestError> {
    Ok(Vec::from_value(
        fetch::<Value>(db, relate.returning(returning).build()?).await?,
    )?)
}

#[test]
fn each_return_form_runs() {
    run(async {
        let db = seeded().await?;
        let relate = || Relate::new(person(1), "likes", person(2)).set("weight", 4_i64);
        assert!(returned(&db, relate(), Returning::None).await?.is_empty());
        assert_eq!(
            returned(&db, relate(), Returning::Null).await?,
            [Value::Null]
        );
        assert_eq!(
            returned(&db, relate(), Returning::Before).await?,
            [Value::None]
        );
        let after = returned(&db, relate(), Returning::After).await?;
        assert!(
            matches!(&after[..], [Value::Object(edge)] if edge.get("weight") == Some(&4_i64.into_value())),
            "{after:?}"
        );
        let diff = returned(&db, relate(), Returning::Diff).await?;
        assert!(matches!(&diff[..], [Value::Array(_)]), "{diff:?}");
        assert_eq!(
            returned(&db, relate(), Returning::value(Expr::field("out"))).await?,
            [person(2).into_value()]
        );
        let fields = Returning::fields([
            Selection::field("weight"),
            Selection::field("out").alias("target"),
        ]);
        assert_eq!(
            returned(&db, relate(), fields).await?,
            [object! { target: person(2), weight: 4_i64 }.into_value()]
        );
        assert_eq!(edges(&db, "likes").await?.len(), 7);
        Ok(())
    });
}

#[test]
fn a_tiny_timeout_stops_the_statement() {
    run(async {
        let db = seeded().await?;
        let query = Relate::new(person(1), "likes", person(2))
            .timeout(Duration::from_nanos(1))
            .build()?;
        assert_eq!(query.sql(), "RELATE $qb_0->likes->$qb_1 TIMEOUT 1ns");
        let error = fetch::<Value>(&db, query).await.unwrap_err().to_string();
        assert!(error.contains("timeout"), "{error}");
        Ok(())
    });
}

#[test]
fn a_nested_relate_renders_in_parentheses_numbers_on_and_runs() -> TestResult {
    let relate = Relate::new(person(1), "likes", person(2))
        .set("weight", 5_i64)
        .returning(Returning::value(Expr::field("weight")));
    let query = Create::new(RecordId::new("log", 1))
        .set("note", "made")
        .set("made", relate)
        .returning(Returning::value(Expr::field("made")))
        .build()?;
    assert_eq!(
        query.sql(),
        "CREATE $qb_0 SET note = $qb_1, made = (RELATE $qb_2->likes->$qb_3 \
         SET weight = $qb_4 RETURN VALUE weight) RETURN VALUE made"
    );
    assert_variables(
        &query,
        &[
            RecordId::new("log", 1).into_value(),
            "made".into_value(),
            person(1).into_value(),
            person(2).into_value(),
            5_i64.into_value(),
        ],
    );
    run(async move {
        let db = seeded().await?;
        assert_eq!(
            fetch::<Value>(&db, query).await?,
            vec![vec![5_i64]].into_value()
        );
        assert_eq!(edges(&db, "likes").await?, [pair(person(1), person(2))]);
        Ok(())
    });
    Ok(())
}

#[test]
fn or_update_with_set_increments_an_existing_edge() {
    run(async {
        let db = seeded().await?;
        let relate = || {
            Relate::new(person(1), RecordId::new("likes", 1), person(2))
                .or_update()
                .set_add("count", 1_i64)
                .set_add_unique("tags", "a")
                .returning(Returning::value(Expr::field("count")))
        };
        let query = relate().build()?;
        assert_eq!(
            query.sql(),
            "RELATE OR UPDATE $qb_0->$qb_1->$qb_2 SET `count` += $qb_3, tags +?= $qb_4 \
             RETURN VALUE `count`"
        );
        assert_variables(
            &query,
            &[
                person(1).into_value(),
                RecordId::new("likes", 1).into_value(),
                person(2).into_value(),
                1_i64.into_value(),
                "a".into_value(),
            ],
        );
        assert_eq!(fetch::<Value>(&db, query).await?, vec![1_i64].into_value());
        assert_eq!(
            fetch::<Value>(&db, relate().build()?).await?,
            vec![2_i64].into_value()
        );
        let tags: Vec<Value> = select_value(&db, "SELECT VALUE tags FROM likes").await?;
        assert_eq!(tags, [vec!["a"].into_value()]);
        assert_eq!(edges(&db, "likes").await?, [pair(person(1), person(2))]);
        Ok(())
    });
}

#[test]
fn or_update_with_a_different_end_fails_and_leaves_the_edge_unchanged() {
    run(async {
        let db = seeded().await?;
        db.query("RELATE person:1->likes:5->article:1")
            .await?
            .check()?;
        let cases = [
            (person(2), article(1), "Cannot change the `in` endpoint"),
            (person(1), person(2), "Cannot change the `out` endpoint"),
        ];
        for (from, to, message) in cases {
            let query = Relate::new(from.clone(), RecordId::new("likes", 5), to.clone())
                .or_update()
                .set("w", 1_i64)
                .build()?;
            assert_eq!(
                query.sql(),
                "RELATE OR UPDATE $qb_0->$qb_1->$qb_2 SET w = $qb_3"
            );
            assert_variables(
                &query,
                &[
                    from.into_value(),
                    RecordId::new("likes", 5).into_value(),
                    to.into_value(),
                    1_i64.into_value(),
                ],
            );
            let error = fetch::<Value>(&db, query).await.unwrap_err().to_string();
            assert!(error.contains(message), "{error}");
        }
        assert_eq!(edges(&db, "likes").await?, [pair(person(1), article(1))]);
        let weights: Vec<Value> = select_value(&db, "SELECT VALUE w FROM likes").await?;
        assert_eq!(weights, [Value::None]);
        Ok(())
    });
}

#[test]
fn a_plain_relate_to_an_existing_edge_id_with_the_same_ends_updates_it() {
    run(async {
        let db = seeded().await?;
        let relate = |weight: i64| {
            Relate::new(person(1), RecordId::new("likes", 7), article(1)).set("w", weight)
        };
        let query = relate(1).build()?;
        assert_eq!(query.sql(), "RELATE $qb_0->$qb_1->$qb_2 SET w = $qb_3");
        assert_variables(
            &query,
            &[
                person(1).into_value(),
                RecordId::new("likes", 7).into_value(),
                article(1).into_value(),
                1_i64.into_value(),
            ],
        );
        fetch::<Value>(&db, query).await?;
        fetch::<Value>(&db, relate(2).build()?).await?;
        let weights: Vec<i64> = select_value(&db, "SELECT VALUE w FROM likes").await?;
        assert_eq!(weights, [2]);
        assert_eq!(edges(&db, "likes").await?, [pair(person(1), article(1))]);
        Ok(())
    });
}

#[test]
fn content_with_an_object_expression_sets_computed_edge_fields() {
    run(async {
        let db = seeded().await?;
        let query = Relate::new(person(1), "likes", person(2))
            .content(Expr::object([("weight", Expr::value(1) + 2)]))
            .returning(Returning::value(Expr::field("weight")))
            .build()?;
        assert_eq!(
            query.sql(),
            "RELATE $qb_0->likes->$qb_1 CONTENT { weight: $qb_2 + $qb_3 } RETURN VALUE weight"
        );
        assert_eq!(fetch::<Value>(&db, query).await?, vec![3_i64].into_value());
        Ok(())
    });
}
