use surrealdb::Surreal;
use surrealdb::engine::local::Db;
use surrealdb::types::{RecordId, SurrealValue, Value};
use surrealdb_extra::query::{
    Batch, Block, Create, Delete, Expr, Field, For, If, IntoExpr, Let, Order, QueryError, Raw,
    Return, Returning, Select, Statements, Throw, Update, Upsert,
};

use crate::embedded_db::{assert_variables, fetch, fresh, results, run};

/// `person:1` with `friend` and `other` both pointing at `person:2`.
async fn people() -> Result<Surreal<Db>, surrealdb::Error> {
    let db = fresh().await?;
    db.query(
        "DEFINE TABLE person;
         CREATE person:2 SET name = 'b';
         CREATE person:1 SET friend = person:2, other = person:2;",
    )
    .await?
    .check()?;
    Ok(db)
}

fn field_of(value: &Value, name: &str) -> Value {
    match value {
        Value::Object(object) => object.get(name).cloned().unwrap_or(Value::None),
        other => panic!("not an object: {other:?}"),
    }
}

fn person_two() -> Value {
    Value::from_t(RecordId::new("person", 2))
}

#[test]
fn a_return_of_a_parameter_gives_the_value_let_set() {
    run(async {
        let db = fresh().await?;
        let query = Return::new(Expr::param("total")).build()?;
        assert_eq!(query.sql(), "RETURN $total");
        assert!(query.variables().is_empty());
        let batch = Batch::new()
            .statement(Let::new("total", 3))
            .statement(Return::new(Expr::param("total")))
            .build()?;
        let values = results(&db, batch).await?;
        assert_eq!(values[1], 3_i64.into_value());
        Ok(())
    });
}

#[test]
fn a_return_of_a_record_fetches_the_fields_given() {
    run(async {
        let db = people().await?;
        let query = Return::new(RecordId::new("person", 1))
            .fetch(["friend"])
            .build()?;
        assert_eq!(query.sql(), "RETURN $qb_0 FETCH friend");
        let record: Value = fetch(&db, query).await?;
        assert_eq!(
            field_of(&field_of(&record, "friend"), "name"),
            "b".into_value()
        );
        assert_eq!(field_of(&record, "other"), person_two());
        Ok(())
    });
}

#[test]
fn two_fetch_calls_append_and_fetch_both_fields() {
    run(async {
        let db = people().await?;
        let query = Return::new(RecordId::new("person", 1))
            .fetch(["friend"])
            .fetch(["other"])
            .build()?;
        assert_eq!(query.sql(), "RETURN $qb_0 FETCH friend, other");
        let record: Value = fetch(&db, query).await?;
        assert_eq!(
            field_of(&field_of(&record, "friend"), "name"),
            "b".into_value()
        );
        assert_eq!(
            field_of(&field_of(&record, "other"), "name"),
            "b".into_value()
        );
        Ok(())
    });
}

/// `person:1` -> `person:2` (`b`) -> `person:3` (`c`) through `friend`.
async fn chain() -> Result<Surreal<Db>, surrealdb::Error> {
    let db = fresh().await?;
    db.query(
        "DEFINE TABLE person;
         CREATE person:3 SET name = 'c';
         CREATE person:2 SET name = 'b', friend = person:3;
         CREATE person:1 SET friend = person:2;",
    )
    .await?
    .check()?;
    Ok(db)
}

#[test]
fn a_fetch_of_a_dotted_path_resolves_the_second_hop() {
    run(async {
        let db = chain().await?;
        let query = Return::new(RecordId::new("person", 1))
            .fetch(["friend", "friend.friend"])
            .build()?;
        assert_eq!(query.sql(), "RETURN $qb_0 FETCH friend, friend.friend");
        assert_variables(&query, &[Value::from_t(RecordId::new("person", 1))]);
        let record: Value = fetch(&db, query).await?;
        let friend = field_of(&record, "friend");
        assert_eq!(field_of(&friend, "name"), "b".into_value());
        assert_eq!(
            field_of(&field_of(&friend, "friend"), "name"),
            "c".into_value()
        );
        Ok(())
    });
}

#[test]
fn a_fetch_of_only_the_dotted_path_also_fetches_its_first_hop() {
    run(async {
        let db = chain().await?;
        let query = Return::new(RecordId::new("person", 1))
            .fetch(["friend.friend"])
            .build()?;
        assert_eq!(query.sql(), "RETURN $qb_0 FETCH friend.friend");
        let record: Value = fetch(&db, query).await?;
        let friend = field_of(&record, "friend");
        assert_eq!(field_of(&friend, "name"), "b".into_value());
        assert_eq!(
            field_of(&field_of(&friend, "friend"), "name"),
            "c".into_value()
        );
        Ok(())
    });
}

/// `person:1` and `person:3` each have `friend = person:2` (`b`).
async fn two_with_a_friend() -> Result<Surreal<Db>, surrealdb::Error> {
    let db = fresh().await?;
    db.query(
        "DEFINE TABLE person;
         CREATE person:2 SET name = 'b';
         CREATE person:1 SET friend = person:2;
         CREATE person:3 SET friend = person:2;",
    )
    .await?
    .check()?;
    Ok(db)
}

fn friend_names(rows: &Value) -> Vec<Value> {
    match rows {
        Value::Array(rows) => rows
            .iter()
            .map(|row| field_of(&field_of(row, "friend"), "name"))
            .collect(),
        other => panic!("not an array: {other:?}"),
    }
}

#[test]
fn a_return_of_a_subquery_fetches_the_field_on_every_row() {
    run(async {
        let db = two_with_a_friend().await?;
        let query = Return::new(
            Select::all()
                .from("person")
                .condition(Expr::field("friend").is_not_none())
                .order(Order::by("id")),
        )
        .fetch(["friend"])
        .build()?;
        assert_eq!(
            query.sql(),
            "RETURN (SELECT * FROM person WHERE friend IS NOT NONE ORDER BY id) FETCH friend"
        );
        assert!(query.variables().is_empty());
        let rows: Value = fetch(&db, query).await?;
        assert_eq!(
            friend_names(&rows),
            vec!["b".into_value(), "b".into_value()]
        );
        Ok(())
    });
}

#[test]
fn a_return_of_an_array_of_records_fetches_the_field_on_every_record() {
    run(async {
        let db = two_with_a_friend().await?;
        let ids = vec![RecordId::new("person", 1), RecordId::new("person", 3)];
        let query = Return::new(ids.clone()).fetch(["friend"]).build()?;
        assert_eq!(query.sql(), "RETURN $qb_0 FETCH friend");
        assert_variables(&query, &[ids.into_value()]);
        let rows: Value = fetch(&db, query).await?;
        assert_eq!(
            friend_names(&rows),
            vec!["b".into_value(), "b".into_value()]
        );
        Ok(())
    });
}

#[test]
fn a_fetching_return_of_a_record_fails_while_its_table_does_not_exist() {
    run(async {
        let db = fresh().await?;
        let query = Return::new(RecordId::new("person", 1))
            .fetch(["friend"])
            .build()?;
        let error = fetch::<Value>(&db, query)
            .await
            .expect_err("the table doesn't exist");
        assert!(error.to_string().contains("does not exist"), "{error}");
        Ok(())
    });
}

#[test]
fn a_top_level_return_is_one_more_result_and_later_statements_run() {
    run(async {
        let db = fresh().await?;
        db.query("DEFINE TABLE log").await?.check()?;
        let batch = Batch::new()
            .statement(Return::new(1))
            .statement(Create::new(RecordId::new("log", "after")))
            .statement(Return::new(2))
            .build()?;
        let values = results(&db, batch).await?;
        assert_eq!(values[0], 1_i64.into_value());
        assert_eq!(values[2], 2_i64.into_value());
        let logs: Vec<Value> = fetch(&db, Select::all().from("log").build()?).await?;
        assert_eq!(logs.len(), 1);
        Ok(())
    });
}

#[test]
fn a_return_in_an_if_branch_ends_the_block_with_its_value() {
    run(async {
        let db = fresh().await?;
        db.query("DEFINE TABLE log").await?.check()?;
        let query = If::when(true)
            .then(
                Block::new()
                    .statement(Return::new(1))
                    .statement(Create::new(RecordId::new("log", "skipped")))
                    .statement(Expr::value(2)),
            )
            .build()?;
        assert_eq!(
            query.sql(),
            "IF $qb_0 { RETURN $qb_1; CREATE $qb_2; $qb_3 }"
        );
        let value: Value = fetch(&db, query).await?;
        assert_eq!(value, 1_i64.into_value());
        let logs: Vec<Value> = fetch(&db, Select::all().from("log").build()?).await?;
        assert!(logs.is_empty(), "{logs:?}");
        Ok(())
    });
}

/// F-003/R-14: SurrealDB ends the `LET` itself at that `RETURN`, so `$v`
/// stays unset; the builder refuses the query.
#[test]
fn a_return_in_an_if_assigned_by_let_fails_to_build_naming_let() {
    let error = Batch::new()
        .statement(Let::new("v", If::when(true).then(Return::new(1))))
        .statement(Return::new(Expr::param("v")))
        .build()
        .unwrap_err();
    assert!(
        matches!(error, QueryError::ReturnInValue { clause: "let", .. }),
        "{error:?}"
    );
    assert_eq!(
        error.to_string(),
        "`RETURN` inside an `IF` used as a value in `let` ends the enclosing statement or clause value; \
         end the branch with the value instead"
    );
}

/// What SurrealDB 4.0 does with the query the builder refuses: the `LET`'s
/// result is `1`, `$v` stays `NONE`, and later statements still run.
#[test]
fn surrealdb_ends_the_let_at_a_return_in_an_if_and_leaves_the_variable_unset() {
    run(async {
        let db = fresh().await?;
        let query = Raw::new("LET $v = (IF true { RETURN 1 }); RETURN $v; RETURN 5;").build()?;
        let values = results(&db, query).await?;
        assert_eq!(
            values,
            vec![1_i64.into_value(), Value::None, 5_i64.into_value()]
        );
        Ok(())
    });
}

#[test]
fn an_empty_fetch_list_fails_build_naming_fetch() {
    let error = Return::new(1).fetch(Vec::<Field>::new()).build();
    assert!(
        matches!(
            error,
            Err(QueryError::EmptyList {
                clause: "fetch",
                ..
            })
        ),
        "{error:?}"
    );
}

#[test]
fn an_empty_fetch_field_fails_build_naming_fetch() {
    for input in ["", "a..b"] {
        let error = Return::new(1).fetch(["friend", input]).build();
        assert!(
            matches!(
                &error,
                Err(QueryError::EmptyName { clause: "fetch", input: given, .. }) if given == input
            ),
            "{input}: {error:?}"
        );
    }
}

#[test]
fn a_return_is_clone_send_sync_and_debug_hides_values() {
    fn assert_traits<T: Clone + Send + Sync + std::fmt::Debug>() {}
    assert_traits::<Return>();
    let statement = Return::new("hunter2").fetch(["friend"]);
    let debug = format!("{:?}", statement.clone());
    assert!(!debug.contains("hunter2"), "{debug}");
    assert!(debug.contains("friend"), "{debug}");
}

/// `IF true { RETURN value }`, an `IF` whose branch ends with a `RETURN`.
fn returning_if(value: impl surrealdb_extra::query::IntoExpr) -> If {
    If::when(true).then(Return::new(value))
}

fn return_in_value_clause(error: &QueryError) -> Option<&'static str> {
    match error {
        QueryError::ReturnInValue { clause, .. } => Some(clause),
        _ => None,
    }
}

#[test]
fn a_return_in_an_if_used_as_a_value_fails_naming_the_clause_it_sits_in() {
    let cases: Vec<(&str, Result<surrealdb_extra::query::Query, QueryError>)> = vec![
        ("let", Let::new("v", returning_if(1)).build()),
        (
            "return",
            Return::new(Expr::value(1) + returning_if(1)).build(),
        ),
        (
            "return",
            Return::new(Expr::array([
                Expr::subquery(returning_if(1)),
                Expr::value(2),
            ]))
            .build(),
        ),
        (
            "value",
            Select::value(Expr::function(
                "string::concat",
                [Expr::subquery(returning_if("a")), Expr::value("b")],
            ))
            .from("p")
            .build(),
        ),
        (
            "value",
            Select::value(Expr::field("tags").method("concat", [returning_if(1)]))
                .from("p")
                .build(),
        ),
        (
            "value",
            Select::value(Expr::subquery(returning_if("a")).call_method("len"))
                .from("p")
                .build(),
        ),
        (
            "merge",
            Update::new("p")
                .merge(Expr::object([("m", returning_if(4))]))
                .build(),
        ),
        (
            "set",
            Update::new("p")
                .set("n", Expr::value(1) + returning_if(5))
                .build(),
        ),
        (
            "if",
            If::when(returning_if(true)).then(Expr::value(1)).build(),
        ),
        (
            "for",
            For::new("x", returning_if(Expr::array([1, 2])), Expr::param("x")).build(),
        ),
        ("throw", Throw::new(returning_if("boom")).build()),
        (
            "from",
            Select::all()
                .from(returning_if(Expr::inline(RecordId::new("p", 1))))
                .build(),
        ),
        (
            "where",
            Select::all()
                .from("p")
                .condition(Expr::field("n").eq(returning_if(1)))
                .build(),
        ),
        (
            "relate",
            surrealdb_extra::query::Relate::new(
                returning_if(Expr::param("a")),
                "likes",
                Expr::param("b"),
            )
            .build(),
        ),
        (
            "value",
            surrealdb_extra::query::Insert::into("p")
                .value(returning_if(Expr::object([("n", 1)])))
                .build(),
        ),
        (
            "let",
            Let::new(
                "v",
                If::when(true).then(
                    Block::new()
                        .statement(For::new("x", Expr::array([1]), Return::new(3)))
                        .statement(Expr::value(4)),
                ),
            )
            .build(),
        ),
        (
            "let",
            Let::new(
                "v",
                If::when(true).then(
                    Block::new()
                        .statement(returning_if(3))
                        .statement(Expr::value(4)),
                ),
            )
            .build(),
        ),
        (
            "let",
            Let::new(
                "v",
                If::when(true).then(Block::new().value(returning_if(3))),
            )
            .build(),
        ),
        (
            "let",
            Let::new(
                "v",
                If::when(true).then(Statements::new().statement(Return::new(3))),
            )
            .build(),
        ),
        (
            "let",
            Let::new("v", returning_if(1).otherwise(Expr::value(2))).build(),
        ),
        ("let", Let::new("v", Expr::group(returning_if(1))).build()),
        (
            "where",
            surrealdb_extra::query::Live::all()
                .from("p")
                .condition(Expr::field("n").eq(returning_if(1)))
                .build(),
        ),
        (
            "patch",
            Update::new("p")
                .patch(Expr::array([Expr::object([("value", returning_if(1))])]))
                .build(),
        ),
        (
            "replace",
            Update::new("p")
                .replace(Expr::object([("n", returning_if(1))]))
                .build(),
        ),
        (
            "values",
            surrealdb_extra::query::Insert::into("p")
                .fields(["n"])
                .values([returning_if(1)])
                .build(),
        ),
        ("expression", (Expr::value(1) + returning_if(1)).build()),
    ];
    for (clause, built) in cases {
        let error = built.expect_err(clause);
        assert_eq!(return_in_value_clause(&error), Some(clause), "{error:?}");
        assert_eq!(
            error.to_string(),
            format!(
                "`RETURN` inside an `IF` used as a value in `{clause}` ends the enclosing statement or clause value; \
                 end the branch with the value instead"
            )
        );
    }
}

/// A fresh database with `p:1` (`n = 1`) and `p:2` (`n = 2`).
async fn numbers() -> Result<Surreal<Db>, surrealdb::Error> {
    let db = fresh().await?;
    db.query("CREATE p:1 SET n = 1; CREATE p:2 SET n = 2;")
        .await?
        .check()?;
    Ok(db)
}

/// Builds, runs on a fresh `numbers()` database and gives the first result.
async fn first_result(
    query: Result<surrealdb_extra::query::Query, QueryError>, sql: &str,
) -> Result<Value, crate::embedded_db::TestError> {
    let query = query?;
    assert_eq!(query.sql(), sql);
    let db = numbers().await?;
    Ok(results(&db, query).await?.remove(0))
}

fn p(key: i64) -> RecordId {
    RecordId::new("p", key)
}

#[test]
fn a_return_in_an_if_that_is_a_whole_per_row_value_builds_and_gives_the_returned_value() {
    run(async {
        let cases: Vec<(
            Result<surrealdb_extra::query::Query, QueryError>,
            &str,
            Value,
        )> = vec![
            (
                Update::new(p(1))
                    .set("n", returning_if(5).otherwise(Expr::value(6)))
                    .returning(Returning::value(Expr::field("n")))
                    .build(),
                "UPDATE $qb_0 SET n = (IF $qb_1 { RETURN $qb_2 } ELSE { $qb_3 }) RETURN VALUE n",
                vec![5_i64].into_value(),
            ),
            (
                Update::new(p(1))
                    .set_add("n", returning_if(5))
                    .returning(Returning::value(Expr::field("n")))
                    .build(),
                "UPDATE $qb_0 SET n += (IF $qb_1 { RETURN $qb_2 }) RETURN VALUE n",
                vec![6_i64].into_value(),
            ),
            (
                Update::new(p(1))
                    .set("n", Expr::group(returning_if(5)))
                    .returning(Returning::value(Expr::field("n")))
                    .build(),
                "UPDATE $qb_0 SET n = (IF $qb_1 { RETURN $qb_2 }) RETURN VALUE n",
                vec![5_i64].into_value(),
            ),
            (
                Select::value(returning_if(7)).from(p(1)).build(),
                "SELECT VALUE (IF $qb_0 { RETURN $qb_1 }) FROM $qb_2",
                vec![7_i64].into_value(),
            ),
            (
                Select::fields([
                    surrealdb_extra::query::Selection::expr(returning_if(7)).alias("x")
                ])
                .from(p(1))
                .build(),
                "SELECT (IF $qb_0 { RETURN $qb_1 }) AS x FROM $qb_2",
                vec![surrealdb::types::object! { x: 7_i64 }].into_value(),
            ),
            (
                Select::value(Expr::field("n"))
                    .from("p")
                    .condition(
                        If::when(Expr::field("n").eq(1))
                            .then(Return::new(true))
                            .otherwise(Expr::value(false)),
                    )
                    .build(),
                "SELECT VALUE n FROM p WHERE (IF n = $qb_0 { RETURN $qb_1 } ELSE { $qb_2 })",
                vec![1_i64].into_value(),
            ),
            (
                Update::new("p")
                    .set("seen", true)
                    .condition(
                        If::when(Expr::field("n").eq(2))
                            .then(Return::new(true))
                            .otherwise(Expr::value(false)),
                    )
                    .returning(Returning::value(Expr::field("n")))
                    .build(),
                "UPDATE p SET seen = $qb_0 WHERE (IF n = $qb_1 { RETURN $qb_2 } ELSE { $qb_3 }) RETURN VALUE n",
                vec![2_i64].into_value(),
            ),
            (
                Upsert::new(p(1))
                    .set("seen", true)
                    .condition(returning_if(true))
                    .returning(Returning::value(Expr::field("seen")))
                    .build(),
                "UPSERT $qb_0 SET seen = $qb_1 WHERE (IF $qb_2 { RETURN $qb_3 }) RETURN VALUE seen",
                vec![true].into_value(),
            ),
            (
                Delete::new("p")
                    .condition(
                        If::when(Expr::field("n").eq(1))
                            .then(Return::new(true))
                            .otherwise(Expr::value(false)),
                    )
                    .returning(Returning::Before)
                    .build(),
                "DELETE p WHERE (IF n = $qb_0 { RETURN $qb_1 } ELSE { $qb_2 }) RETURN BEFORE",
                vec![surrealdb::types::object! { id: p(1), n: 1_i64 }].into_value(),
            ),
            (
                Update::new(p(1))
                    .set("seen", 2)
                    .returning(Returning::value(returning_if(9)))
                    .build(),
                "UPDATE $qb_0 SET seen = $qb_1 RETURN VALUE (IF $qb_2 { RETURN $qb_3 })",
                vec![9_i64].into_value(),
            ),
            (
                Update::new(p(1))
                    .set("seen", 2)
                    .returning(Returning::fields([
                        surrealdb_extra::query::Selection::expr(returning_if(9)).alias("x"),
                    ]))
                    .build(),
                "UPDATE $qb_0 SET seen = $qb_1 RETURN (IF $qb_2 { RETURN $qb_3 }) AS x",
                vec![surrealdb::types::object! { x: 9_i64 }].into_value(),
            ),
            (
                Create::new(p(3))
                    .content(returning_if(Expr::object([("a", 1)])))
                    .returning(Returning::value(Expr::field("a")))
                    .build(),
                "CREATE $qb_0 CONTENT (IF $qb_1 { RETURN { a: $qb_2 } }) RETURN VALUE a",
                vec![1_i64].into_value(),
            ),
            (
                Update::new(p(1))
                    .merge(returning_if(Expr::object([("a", 1)])))
                    .returning(Returning::value(Expr::field("a")))
                    .build(),
                "UPDATE $qb_0 MERGE (IF $qb_1 { RETURN { a: $qb_2 } }) RETURN VALUE a",
                vec![1_i64].into_value(),
            ),
            (
                surrealdb_extra::query::Insert::into("p")
                    .value(Expr::object([("id", 1)]))
                    .on_duplicate_set("n", returning_if(8))
                    .returning(Returning::value(Expr::field("n")))
                    .build(),
                "INSERT INTO p { id: $qb_0 } ON DUPLICATE KEY UPDATE n = (IF $qb_1 { RETURN $qb_2 }) RETURN VALUE n",
                vec![8_i64].into_value(),
            ),
            (
                Return::new(returning_if(1).otherwise(Expr::value(2))).build(),
                "RETURN (IF $qb_0 { RETURN $qb_1 } ELSE { $qb_2 })",
                1_i64.into_value(),
            ),
            (
                Batch::new().statement(returning_if(1).into_expr()).build(),
                "(IF $qb_0 { RETURN $qb_1 });",
                1_i64.into_value(),
            ),
            (
                Expr::subquery(returning_if(1)).build(),
                "(IF $qb_0 { RETURN $qb_1 })",
                1_i64.into_value(),
            ),
            (
                If::when(true)
                    .then(Block::new().value(returning_if(3)))
                    .build(),
                "IF $qb_0 { (IF $qb_1 { RETURN $qb_2 }) }",
                3_i64.into_value(),
            ),
            (
                Update::new(p(1))
                    .set(
                        "n",
                        If::when(true).then(
                            Block::new()
                                .statement(Update::new(p(2)).set("n", returning_if(20)))
                                .statement(Return::new(3)),
                        ),
                    )
                    .returning(Returning::value(Expr::field("n")))
                    .build(),
                "UPDATE $qb_0 SET n = (IF $qb_1 { UPDATE $qb_2 SET n = (IF $qb_3 { RETURN $qb_4 }); \
                 RETURN $qb_5 }) RETURN VALUE n",
                vec![3_i64].into_value(),
            ),
        ];
        for (query, sql, expected) in cases {
            assert_eq!(first_result(query, sql).await?, expected, "{sql}");
        }
        Ok(())
    });
}
