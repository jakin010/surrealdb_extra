use std::time::Duration;

use surrealdb::types::{RecordId, SurrealValue, Uuid, Value};
use surrealdb_extra::query::{
    Batch, Block, Break, Continue, Create, Expr, For, If, Insert, Kill, Let, Live, QueryError, Raw,
    Relate, Return, Select, Sleep, Throw, Transaction, Update, Upsert,
};

use crate::embedded_db::{assert_variables, fresh, ids_of, results, run, select_value};

fn let_user_then_set_account_owner() -> Batch {
    Batch::new()
        .statement(Let::new(
            "user",
            Create::new(RecordId::new("person", "tobie")).set("name", "Tobie"),
        ))
        .statement(
            Update::new(RecordId::new("account", "tobie"))
                .set("owner", Expr::param("user").part("id")),
        )
}

#[test]
fn a_let_then_an_update_render_with_one_numbering_in_statement_order() {
    let query = let_user_then_set_account_owner().build().unwrap();
    assert_eq!(
        query.sql(),
        "LET $user = (CREATE $qb_0 SET name = $qb_1); UPDATE $qb_2 SET owner = $user.id;"
    );
    assert_eq!(query.variables().len(), 3);
    assert_eq!(
        query.variables().get("qb_0"),
        Some(&RecordId::new("person", "tobie").into_value())
    );
    assert_eq!(
        query.variables().get("qb_1"),
        Some(&"Tobie".to_string().into_value())
    );
    assert_eq!(
        query.variables().get("qb_2"),
        Some(&RecordId::new("account", "tobie").into_value())
    );
}

#[test]
fn an_update_reads_the_variable_an_earlier_let_set_and_each_statement_gives_one_result() {
    run(async {
        let db = fresh().await?;
        db.query("CREATE account:tobie").await?.check()?;
        let values = results(&db, let_user_then_set_account_owner().build()?).await?;
        assert_eq!(values.len(), 2);
        assert_eq!(values[0], Value::None);

        let owner: Option<RecordId> = db
            .query("SELECT VALUE owner FROM ONLY account:tobie")
            .await?
            .check()?
            .take(0)?;
        assert_eq!(owner, Some(RecordId::new("person", "tobie")));

        let updated: Vec<Option<RecordId>> = db
            .query("$result.owner")
            .bind(("result", values[1].clone()))
            .await?
            .check()?
            .take(0)?;
        assert_eq!(updated, vec![Some(RecordId::new("person", "tobie"))]);
        Ok(())
    });
}

fn flag_batch() -> Batch {
    Batch::new()
        .statement(Let::new(
            "v",
            If::when(Expr::param("flag"))
                .then(Expr::value("yes"))
                .otherwise(Expr::value("no")),
        ))
        .statement(Expr::param("v"))
}

#[test]
fn an_if_as_a_let_value_renders_in_parentheses_and_gives_the_taken_branch() {
    run(async {
        let db = fresh().await?;
        let query = flag_batch().build()?;
        assert_eq!(
            query.sql(),
            "LET $v = (IF $flag { $qb_0 } ELSE { $qb_1 }); $v;"
        );
        for (flag, expected) in [(true, "yes"), (false, "no")] {
            let (sql, variables) = flag_batch().build()?.into_parts();
            let mut response = db
                .query(sql)
                .bind(variables)
                .bind(("flag", flag))
                .await?
                .check()?;
            assert_eq!(response.num_statements(), 2);
            assert_eq!(response.take::<Value>(0)?, Value::None);
            assert_eq!(
                response.take::<Value>(1)?,
                expected.to_string().into_value()
            );
        }
        Ok(())
    });
}

#[test]
fn an_empty_batch_fails_with_an_error_naming_the_empty_batch() {
    let error = Batch::new().build().unwrap_err();
    assert!(matches!(error, QueryError::EmptyBatch { .. }), "{error:?}");
    assert!(error.to_string().contains("empty batch"), "{error}");
}

#[test]
fn a_let_and_a_raw_binding_of_one_name_fail_in_either_order_naming_it() {
    let let_first = Batch::new()
        .statement(Let::new("x", 2_i64))
        .statement(Raw::new("$x").bind("x", 1_i64));
    let raw_first = Batch::new()
        .statement(Raw::new("$x").bind("x", 1_i64))
        .statement(Let::new("x", 2_i64));
    for batch in [let_first, raw_first] {
        let error = batch.build().unwrap_err();
        assert!(
            matches!(&error, QueryError::LetShadowsBinding { name, .. } if name == "x"),
            "{error:?}"
        );
        assert!(error.to_string().contains("`x`"), "{error}");
    }
}

#[test]
fn a_let_read_by_a_raw_fragment_that_binds_nothing_builds_and_runs() {
    run(async {
        let db = fresh().await?;
        let query = Batch::new()
            .statement(Let::new("x", 41_i64))
            .statement(Raw::new("$x + 1"))
            .build()?;
        assert_eq!(query.sql(), "LET $x = $qb_0; $x + 1;");
        let values = results(&db, query).await?;
        assert_eq!(values, vec![Value::None, 42_i64.into_value()]);
        Ok(())
    });
}

#[test]
fn every_statement_gives_one_result_in_order() {
    run(async {
        let db = fresh().await?;
        let query = Batch::new()
            .statement(Expr::value(1_i64))
            .statement(Let::new("a", 2_i64))
            .statement(Expr::value(3_i64))
            .statement(Expr::param("a"))
            .build()?;
        assert_eq!(query.sql(), "$qb_0; LET $a = $qb_1; $qb_2; $a;");
        let values = results(&db, query).await?;
        assert_eq!(
            values,
            vec![
                1_i64.into_value(),
                Value::None,
                3_i64.into_value(),
                2_i64.into_value(),
            ]
        );
        Ok(())
    });
}

#[test]
fn batch_is_clone_send_and_sync() {
    fn assert_traits<T: Clone + Send + Sync>() {}
    assert_traits::<Batch>();
}

#[test]
fn debug_of_a_batch_redacts_bound_values() {
    let batch = Batch::new()
        .statement(Let::new("secret", "hunter2"))
        .statement(Raw::new("$p").bind("p", "hunter3"))
        .statement(Update::new(RecordId::new("account", "a")).set("password", "hunter4"));
    for debug in [format!("{batch:?}"), format!("{batch:#?}")] {
        assert!(debug.contains("<redacted>"), "{debug}");
        assert!(!debug.contains("hunter"), "{debug}");
    }
}

#[test]
fn a_let_inside_a_block_sets_its_variable_only_until_the_end_of_the_block() {
    run(async {
        let db = fresh().await?;
        let query = Batch::new()
            .statement(
                If::when(true).then(
                    Block::new()
                        .statement(Let::new("x", 1_i64))
                        .statement(Expr::param("x")),
                ),
            )
            .statement(Expr::param("x"))
            .build()?;
        assert_eq!(query.sql(), "IF $qb_0 { LET $x = $qb_1; $x }; $x;");
        let values = results(&db, query).await?;
        assert_eq!(values, vec![1_i64.into_value(), Value::None]);
        Ok(())
    });
}

#[test]
fn a_let_inside_a_block_rejects_a_raw_binding_of_its_name_in_another_statement() {
    let block_let = || If::when(true).then(Block::new().statement(Let::new("x", 1_i64)));
    let let_first = Batch::new()
        .statement(block_let())
        .statement(Raw::new("$x").bind("x", 2));
    let raw_first = Batch::new()
        .statement(Raw::new("$x").bind("x", 2))
        .statement(block_let());
    for batch in [let_first, raw_first] {
        let error = batch.build().unwrap_err();
        assert!(
            matches!(&error, QueryError::LetShadowsBinding { name, .. } if name == "x"),
            "{error:?}"
        );
    }
}

#[test]
fn an_expr_statement_comparing_a_parameter_with_equals_runs_as_a_comparison() {
    run(async {
        let db = fresh().await?;
        let batch = Batch::new()
            .statement(Let::new("a", 1))
            .statement(Expr::param("a").eq(1))
            .statement(Expr::value(3).eq(3));
        let query = batch.build()?;
        assert_eq!(
            query.sql(),
            "LET $a = $qb_0; ($a = $qb_1); ($qb_2 = $qb_3);"
        );
        let values = results(&db, query).await?;
        assert_eq!(values[1..], [Value::Bool(true), Value::Bool(true)]);
        Ok(())
    });
}

#[test]
fn a_transaction_with_a_parameter_comparison_in_an_if_block_runs() {
    run(async {
        let db = fresh().await?;
        let transaction = Transaction::begin()
            .statement(Let::new("bal", 5))
            .statement(If::when(Expr::inline(true)).then(Expr::param("bal").eq(5)))
            .commit();
        let values = results(&db, transaction.build()?).await?;
        assert_eq!(values.get(2), Some(&Value::Bool(true)));
        Ok(())
    });
}

fn person(key: &str) -> RecordId {
    RecordId::new("person", key)
}

/// A loop over 1 to 4 that skips 2, stops at 4 and creates a `c` record for
/// the others.
fn skip_two_stop_at_four() -> For {
    For::new(
        "n",
        vec![1_i64, 2, 3, 4],
        Block::new()
            .statement(If::when(Expr::param("n").eq(2_i64)).then(Continue))
            .statement(If::when(Expr::param("n").eq(4_i64)).then(Break))
            .statement(Create::new("c").set("v", Expr::param("n"))),
    )
}

fn every_new_statement() -> Batch {
    Batch::new()
        .statement(Upsert::new(person("a")).set("n", 1_i64))
        .statement(Insert::into("person").value(Expr::object([("id", person("b"))])))
        .statement(Relate::new(person("a"), "knows", person("b")).set("year", 2020_i64))
        .statement(skip_two_stop_at_four())
        .statement(Sleep::new(Duration::from_millis(1)))
        .statement(Return::new("done"))
}

#[test]
fn every_new_statement_runs_in_a_batch_with_one_numbering_and_one_result_each() {
    run(async {
        let query = every_new_statement().build()?;
        assert_eq!(
            query.sql(),
            "UPSERT $qb_0 SET n = $qb_1; INSERT INTO person { id: $qb_2 }; \
             RELATE $qb_3->knows->$qb_4 SET year = $qb_5; \
             FOR $n IN $qb_6 { IF $n = $qb_7 { CONTINUE }; IF $n = $qb_8 { BREAK }; \
             CREATE c SET v = $n }; SLEEP 1ms; RETURN $qb_9;"
        );
        assert_variables(
            &query,
            &[
                person("a").into_value(),
                1_i64.into_value(),
                person("b").into_value(),
                person("a").into_value(),
                person("b").into_value(),
                2020_i64.into_value(),
                vec![1_i64, 2, 3, 4].into_value(),
                2_i64.into_value(),
                4_i64.into_value(),
                "done".into_value(),
            ],
        );

        let db = fresh().await?;
        let values = results(&db, query).await?;
        assert_eq!(values.len(), 6);
        let upserted = Vec::<Value>::from_value(values[0].clone())?;
        assert_eq!(ids_of(upserted), vec![person("a").into_value()]);
        let inserted = Vec::<Value>::from_value(values[1].clone())?;
        assert_eq!(ids_of(inserted), vec![person("b").into_value()]);
        assert_eq!(values[3..], [Value::None, Value::None, "done".into_value()]);
        let edges: Vec<Value> =
            select_value(&db, "SELECT VALUE [in, out, year] FROM knows").await?;
        assert_eq!(
            edges,
            vec![
                vec![
                    person("a").into_value(),
                    person("b").into_value(),
                    2020_i64.into_value()
                ]
                .into_value()
            ]
        );
        let counted: Vec<i64> = select_value(&db, "SELECT VALUE v FROM c ORDER BY v").await?;
        assert_eq!(counted, vec![1, 3]);
        Ok(())
    });
}

#[test]
fn a_return_in_a_for_body_stops_the_loop_and_is_the_for_result_in_a_batch() {
    run(async {
        let query = Batch::new()
            .statement(For::new(
                "n",
                vec![1_i64, 2, 3],
                Block::new()
                    .statement(
                        If::when(Expr::param("n").eq(2_i64)).then(Return::new(Expr::param("n"))),
                    )
                    .statement(Create::new("c").set("v", Expr::param("n"))),
            ))
            .statement(Expr::value("after"))
            .build()?;
        assert_eq!(
            query.sql(),
            "FOR $n IN $qb_0 { IF $n = $qb_1 { RETURN $n }; CREATE c SET v = $n }; $qb_2;"
        );
        let db = fresh().await?;
        let values = results(&db, query).await?;
        assert_eq!(values, vec![2_i64.into_value(), "after".into_value()]);
        let counted: Vec<i64> = select_value(&db, "SELECT VALUE v FROM c").await?;
        assert_eq!(counted, vec![1]);
        Ok(())
    });
}

#[test]
fn nested_upsert_insert_and_relate_render_in_parentheses_numbered_in_text_order() {
    run(async {
        let query = Batch::new()
            .statement(Let::new("a", Upsert::new(person("a")).set("n", 1_i64)))
            .statement(
                Select::all()
                    .from(Upsert::new(person("c")).set("n", 2_i64))
                    .condition(Expr::field("n").eq(2_i64)),
            )
            .statement(Let::new(
                "b",
                Insert::into("person").value(Expr::object([("id", person("b"))])),
            ))
            .statement(
                Select::all()
                    .from(Insert::into("person").value(Expr::object([
                        ("id", Expr::value(person("d"))),
                        ("n", Expr::value(4_i64)),
                    ])))
                    .condition(Expr::field("n").eq(4_i64)),
            )
            .statement(Let::new(
                "r",
                Relate::new(person("a"), "knows", person("b")),
            ))
            .statement(
                Select::value(Expr::field("out"))
                    .from(Relate::new(person("c"), "knows", person("d")).set("w", 6_i64)),
            )
            .statement(Expr::array([
                Expr::param("a").part("id"),
                Expr::param("b").part("id"),
                Expr::param("r").part("out"),
            ]))
            .build()?;
        assert_eq!(
            query.sql(),
            "LET $a = (UPSERT $qb_0 SET n = $qb_1); \
             SELECT * FROM (UPSERT $qb_2 SET n = $qb_3) WHERE n = $qb_4; \
             LET $b = (INSERT INTO person { id: $qb_5 }); \
             SELECT * FROM (INSERT INTO person { id: $qb_6, n: $qb_7 }) WHERE n = $qb_8; \
             LET $r = (RELATE $qb_9->knows->$qb_10); \
             SELECT VALUE `out` FROM (RELATE $qb_11->knows->$qb_12 SET w = $qb_13); \
             [$a.id, $b.id, $r.`out`];"
        );
        assert_variables(
            &query,
            &[
                person("a").into_value(),
                1_i64.into_value(),
                person("c").into_value(),
                2_i64.into_value(),
                2_i64.into_value(),
                person("b").into_value(),
                person("d").into_value(),
                4_i64.into_value(),
                4_i64.into_value(),
                person("a").into_value(),
                person("b").into_value(),
                person("c").into_value(),
                person("d").into_value(),
                6_i64.into_value(),
            ],
        );

        let db = fresh().await?;
        let values = results(&db, query).await?;
        assert_eq!(values.len(), 7);
        assert_eq!(
            ids_of(Vec::<Value>::from_value(values[1].clone())?),
            vec![person("c").into_value()]
        );
        assert_eq!(
            ids_of(Vec::<Value>::from_value(values[3].clone())?),
            vec![person("d").into_value()]
        );
        assert_eq!(values[5], vec![person("d")].into_value());
        let ids = vec![
            vec![person("a")].into_value(),
            vec![person("b")].into_value(),
            vec![person("b")].into_value(),
        ];
        assert_eq!(values[6], ids.into_value());
        Ok(())
    });
}

#[test]
fn live_and_kill_run_in_a_batch_beside_other_statements() {
    run(async {
        let live = Batch::new()
            .statement(Create::new(person("a")))
            .statement(
                Live::all()
                    .from("person")
                    .condition(Expr::field("n").gt(1_i64)),
            )
            .statement(Expr::value(1_i64))
            .build()?;
        assert_eq!(
            live.sql(),
            "CREATE $qb_0; LIVE SELECT * FROM person WHERE n > $qb_1; $qb_2;"
        );
        let db = fresh().await?;
        // The SDK kills a live query when its response is dropped, so the
        // response stays alive until the KILL has run.
        let (sql, variables) = live.into_parts();
        let mut live_response = db.query(sql).bind(variables).await?.check()?;
        assert_eq!(live_response.num_statements(), 3);
        assert_eq!(live_response.take::<Value>(2)?, 1_i64.into_value());
        let id = Uuid::from_value(live_response.take::<Value>(1)?)?;

        let kill = Batch::new()
            .statement(Kill::new(id))
            .statement(Expr::value(2_i64))
            .build()?;
        assert_eq!(kill.sql(), "KILL $qb_0; $qb_1;");
        assert_variables(&kill, &[id.into_value(), 2_i64.into_value()]);
        let values = results(&db, kill).await?;
        assert_eq!(values, vec![Value::None, 2_i64.into_value()]);
        drop(live_response);
        Ok(())
    });
}

fn log(key: &str) -> RecordId {
    RecordId::new("log", key)
}

#[test]
fn a_throw_in_a_batch_fails_only_its_own_result_and_the_later_statements_still_run() {
    run(async {
        let query = Batch::new()
            .statement(Create::new(log("before")))
            .statement(Throw::new("stop"))
            .statement(Create::new(log("after")))
            .build()?;
        assert_eq!(query.sql(), "CREATE $qb_0; THROW $qb_1; CREATE $qb_2;");
        assert_variables(
            &query,
            &[
                log("before").into_value(),
                "stop".into_value(),
                log("after").into_value(),
            ],
        );

        let db = fresh().await?;
        let mut response = query.db(&db).await?;
        assert_eq!(response.num_statements(), 3);
        let errors = response.take_errors();
        let failed: Vec<&usize> = errors.keys().collect();
        assert_eq!(failed, [&1]);
        let message = errors[&1].to_string();
        assert!(message.contains("An error occurred: stop"), "{message}");
        let ids: Vec<RecordId> = select_value(&db, "SELECT VALUE id FROM log ORDER BY id").await?;
        assert_eq!(ids, [log("after"), log("before")]);
        Ok(())
    });
}

#[test]
fn a_failing_statement_in_a_batch_leaves_the_other_results_and_their_writes() {
    run(async {
        let query = Batch::new()
            .statement(Create::new(person("a")))
            .statement(Raw::new("CREATE person:a"))
            .statement(Create::new(person("b")))
            .statement(Expr::value(1_i64))
            .build()?;
        assert_eq!(
            query.sql(),
            "CREATE $qb_0; CREATE person:a; CREATE $qb_1; $qb_2;"
        );
        assert_variables(
            &query,
            &[
                person("a").into_value(),
                person("b").into_value(),
                1_i64.into_value(),
            ],
        );

        let db = fresh().await?;
        let mut response = query.db(&db).await?;
        assert_eq!(response.num_statements(), 4);
        let errors = response.take_errors();
        let failed: Vec<&usize> = errors.keys().collect();
        assert_eq!(failed, [&1]);
        let message = errors[&1].to_string();
        assert!(message.contains("already exists"), "{message}");
        let created = Vec::<Value>::from_value(response.take::<Value>(2)?)?;
        assert_eq!(ids_of(created), vec![person("b").into_value()]);
        assert_eq!(response.take::<Value>(3)?, 1_i64.into_value());
        let ids: Vec<RecordId> =
            select_value(&db, "SELECT VALUE id FROM person ORDER BY id").await?;
        assert_eq!(ids, [person("a"), person("b")]);
        Ok(())
    });
}
