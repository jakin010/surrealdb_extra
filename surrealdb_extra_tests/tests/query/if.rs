use std::time::Duration;

use surrealdb::Surreal;
use surrealdb::engine::local::Db;
use surrealdb::types::{RecordId, SurrealValue, Value, object};
use surrealdb_extra::query::{
    Batch, Block, Break, Continue, Create, Delete, Expr, For, If, IfCondition, IfElse, Insert, Let,
    Query, QueryError, Relate, Return, Select, Selection, Sleep, Throw, Update, Upsert,
};

use crate::embedded_db::{TestError, assert_variables, fetch, fresh, run, select_value};

/// `account:one` with `empty = false`, and persons `a` (vip) and `b`.
async fn seeded() -> Result<Surreal<Db>, surrealdb::Error> {
    let db = fresh().await?;
    db.query(
        "DEFINE TABLE account; DEFINE TABLE person; DEFINE TABLE log;
         CREATE account:one SET empty = false;
         CREATE person:a SET vip = true;
         CREATE person:b SET vip = false;",
    )
    .await?
    .check()?;
    Ok(db)
}

/// The value of the query's only statement, with `$balance` bound by the SDK.
async fn run_with_balance<T: SurrealValue>(
    db: &Surreal<Db>, query: Query, balance: i64,
) -> Result<T, TestError> {
    let (sql, variables) = query.into_parts();
    let value: Value = db
        .query(sql)
        .bind(variables)
        .bind(("balance", balance))
        .await?
        .check()?
        .take(0)?;
    Ok(T::from_value(value)?)
}

fn account() -> RecordId {
    RecordId::new("account", "one")
}

fn throw_or_mark_empty_or_ok() -> IfElse {
    If::when(Expr::param("balance").lt(0))
        .then(Throw::new("insufficient funds"))
        .else_if(
            Expr::param("balance").eq(0),
            Block::new()
                .statement(Update::new(account()).set("empty", true))
                .statement(Expr::value("empty")),
        )
        .otherwise(Expr::value("ok"))
}

/// Three branches of two statements each: each writes a `log` record, then
/// gives its name.
fn three_branches() -> IfElse {
    let branch = |name: &str| {
        Block::new()
            .statement(Create::new(RecordId::new("log", name)).set("branch", name.to_string()))
            .statement(Update::new(account()).set("last", name.to_string()))
            .statement(Expr::value(name.to_string()))
    };
    If::when(Expr::param("balance").lt(0))
        .then(branch("negative"))
        .else_if(Expr::param("balance").eq(0), branch("zero"))
        .otherwise(branch("positive"))
}

#[test]
fn a_throw_else_if_and_else_render_in_order_with_their_values_numbered_in_order() {
    let query = throw_or_mark_empty_or_ok().build().unwrap();
    assert_eq!(
        query.sql(),
        "IF $balance < $qb_0 { THROW $qb_1 } ELSE IF $balance = $qb_2 \
         { UPDATE $qb_3 SET empty = $qb_4; $qb_5 } ELSE { $qb_6 }"
    );
    assert_variables(
        &query,
        &[
            0_i64.into_value(),
            "insufficient funds".into_value(),
            0_i64.into_value(),
            account().into_value(),
            true.into_value(),
            "empty".into_value(),
            "ok".into_value(),
        ],
    );
}

#[test]
fn a_throw_else_if_and_else_each_run_on_the_database_for_their_balance() {
    run(async {
        let db = seeded().await?;
        let query = || throw_or_mark_empty_or_ok().build();

        let result: String = run_with_balance(&db, query()?, 5).await?;
        assert_eq!(result, "ok");
        let empty: bool = select_value(&db, "SELECT VALUE empty FROM ONLY account:one").await?;
        assert!(!empty);

        let result: String = run_with_balance(&db, query()?, 0).await?;
        assert_eq!(result, "empty");
        let empty: bool = select_value(&db, "SELECT VALUE empty FROM ONLY account:one").await?;
        assert!(empty);

        let error = run_with_balance::<Value>(&db, query()?, -1)
            .await
            .err()
            .ok_or("the negative branch didn't throw")?
            .to_string();
        assert!(
            error.contains("An error occurred: insufficient funds"),
            "{error}"
        );
        Ok(())
    });
}

#[test]
fn the_branch_taken_returns_its_last_value_and_runs_its_other_statements() {
    run(async {
        for (balance, name) in [(-3, "negative"), (0, "zero"), (7, "positive")] {
            let db = seeded().await?;
            let result: String = run_with_balance(&db, three_branches().build()?, balance).await?;
            assert_eq!(result, name);
            let logged: Vec<String> = select_value(&db, "SELECT VALUE branch FROM log").await?;
            assert_eq!(logged, vec![name.to_string()]);
            let last: String = select_value(&db, "SELECT VALUE last FROM ONLY account:one").await?;
            assert_eq!(last, name);
        }
        Ok(())
    });
}

#[test]
fn an_empty_block_renders_braces_and_the_database_returns_none() {
    run(async {
        let query = If::when(true).then(Block::new()).build()?;
        assert_eq!(query.sql(), "IF $qb_0 {}");
        let result: Value = fetch(&seeded().await?, query).await?;
        assert_eq!(result, Value::None);
        Ok(())
    });
}

#[test]
fn an_if_without_else_whose_condition_fails_returns_none() {
    run(async {
        let query = If::when(false).then(Expr::value(1_i64)).build()?;
        assert_eq!(query.sql(), "IF $qb_0 { $qb_1 }");
        let result: Value = fetch(&seeded().await?, query).await?;
        assert_eq!(result, Value::None);
        Ok(())
    });
}

#[test]
fn else_if_branches_render_in_call_order_and_the_first_true_one_runs() {
    run(async {
        let query = If::when(false)
            .then(Expr::value("first"))
            .else_if(false, Expr::value("second"))
            .else_if(true, Expr::value("third"))
            .else_if(true, Expr::value("fourth"))
            .build()?;
        assert_eq!(
            query.sql(),
            "IF $qb_0 { $qb_1 } ELSE IF $qb_2 { $qb_3 } ELSE IF $qb_4 { $qb_5 } \
             ELSE IF $qb_6 { $qb_7 }"
        );
        let result: String = fetch(&seeded().await?, query).await?;
        assert_eq!(result, "third");
        Ok(())
    });
}

#[test]
fn a_nested_if_runs_inside_a_block() {
    run(async {
        let inner = If::when(Expr::param("balance").gt(10))
            .then(Expr::value("rich"))
            .otherwise(Expr::value("modest"));
        let query = If::when(Expr::param("balance").gt(0))
            .then(inner)
            .otherwise(Expr::value("broke"))
            .build()?;
        assert_eq!(
            query.sql(),
            "IF $balance > $qb_0 { IF $balance > $qb_1 { $qb_2 } ELSE { $qb_3 } } \
             ELSE { $qb_4 }"
        );
        let db = seeded().await?;
        let rich: String = run_with_balance(&db, query.clone(), 20).await?;
        let modest: String = run_with_balance(&db, query.clone(), 5).await?;
        let broke: String = run_with_balance(&db, query, -5).await?;
        assert_eq!(
            (rich.as_str(), modest.as_str(), broke.as_str()),
            ("rich", "modest", "broke")
        );
        Ok(())
    });
}

#[test]
fn an_if_in_a_selection_renders_in_parentheses_and_numbers_on() {
    run(async {
        let label = If::when(Expr::field("vip"))
            .then(Expr::value("gold"))
            .otherwise(Expr::value("plain"));
        let query = Select::fields([
            Selection::field("id"),
            Selection::expr(label).alias("label"),
        ])
        .from("person")
        .condition(Expr::field("id").ne(RecordId::new("person", "z")))
        .build()?;
        assert_eq!(
            query.sql(),
            "SELECT id, (IF vip { $qb_0 } ELSE { $qb_1 }) AS label FROM person WHERE id != $qb_2"
        );
        assert_variables(
            &query,
            &[
                "gold".into_value(),
                "plain".into_value(),
                RecordId::new("person", "z").into_value(),
            ],
        );
        let (sql, variables) = query.into_parts();
        let db = seeded().await?;
        let labels: Vec<String> = {
            let value: Value = db
                .query(format!("SELECT VALUE label FROM ({sql}) ORDER BY id"))
                .bind(variables)
                .await?
                .check()?
                .take(0)?;
            Vec::<String>::from_value(value)?
        };
        assert_eq!(labels, vec!["gold".to_string(), "plain".to_string()]);
        Ok(())
    });
}

#[test]
fn an_if_without_else_as_an_operand_renders_in_parentheses() {
    run(async {
        let query = Select::value(
            Expr::value(10_i64) + If::when(Expr::field("vip")).then(Expr::value(5_i64)),
        )
        .from_only(RecordId::new("person", "a"))
        .build()?;
        assert_eq!(
            query.sql(),
            "SELECT VALUE $qb_0 + (IF vip { $qb_1 }) FROM ONLY $qb_2"
        );
        let total: i64 = fetch(&seeded().await?, query).await?;
        assert_eq!(total, 15);
        Ok(())
    });
}

#[test]
fn an_if_as_a_target_renders_in_parentheses_and_the_database_selects_from_it() {
    run(async {
        let source = If::when(Expr::param("balance").gt(0))
            .then(
                Select::all()
                    .from("person")
                    .condition(Expr::field("vip").eq(true)),
            )
            .otherwise(Select::all().from("account"));
        let query = Select::value(Expr::field("id"))
            .from(source)
            .condition(Expr::field("id").ne(RecordId::new("person", "z")))
            .build()?;
        assert_eq!(
            query.sql(),
            "SELECT VALUE id FROM (IF $balance > $qb_0 { SELECT * FROM person WHERE vip = $qb_1 } \
             ELSE { SELECT * FROM account }) WHERE id != $qb_2"
        );
        let db = seeded().await?;
        let ids: Vec<RecordId> = run_with_balance(&db, query.clone(), 1).await?;
        assert_eq!(ids, vec![RecordId::new("person", "a")]);
        let ids: Vec<RecordId> = run_with_balance(&db, query, 0).await?;
        assert_eq!(ids, vec![account()]);
        Ok(())
    });
}

#[test]
fn an_error_in_a_branch_is_the_build_error() {
    let error = If::when(true)
        .then(Block::new())
        .otherwise(Expr::param("qb_0"))
        .build()
        .unwrap_err();
    assert!(
        matches!(&error, QueryError::ReservedPrefix { name, prefix, .. } if name == "qb_0" && prefix == "qb_"),
        "{error}"
    );
}

#[test]
fn the_if_types_are_clone_send_and_sync() {
    fn assert_traits<T: Clone + Send + Sync>() {}
    assert_traits::<If>();
    assert_traits::<IfCondition>();
    assert_traits::<IfElse>();
    assert_traits::<Block>();
}

#[test]
fn debug_of_every_if_type_redacts_bound_values() {
    let condition = If::when(Expr::field("password").eq("hunter2"));
    let block = Block::new().statement(Throw::new("hunter3"));
    let statement = condition.clone().then(block.clone());
    let with_else = statement.clone().otherwise(Expr::value("hunter4"));
    for debug in [
        format!("{condition:?}"),
        format!("{block:?}"),
        format!("{statement:?}"),
        format!("{with_else:#?}"),
    ] {
        assert!(debug.contains("<redacted>"), "{debug}");
        assert!(!debug.contains("hunter"), "{debug}");
    }
}

/// The value of the query's only statement, with `$e` bound by the SDK.
async fn run_with_email(db: &Surreal<Db>, query: Query, email: &str) -> Result<Value, TestError> {
    let (sql, variables) = query.into_parts();
    let value: Value = db
        .query(sql)
        .bind(variables)
        .bind(("e", email.to_string()))
        .await?
        .check()?
        .take(0)?;
    Ok(value)
}

fn sign_up() -> IfElse {
    let taken = Select::all()
        .from("person")
        .condition(Expr::field("email").eq(Expr::param("e")));
    If::when(Expr::function("count", [Expr::subquery(taken)]).gt(0))
        .then(Throw::new("taken"))
        .otherwise(Create::new("person").set("email", Expr::param("e")))
}

#[test]
fn an_if_whose_condition_counts_a_subquery_renders_it_in_parentheses() {
    let query = sign_up().build().unwrap();
    assert_eq!(
        query.sql(),
        "IF count((SELECT * FROM person WHERE email = $e)) > $qb_0 { THROW $qb_1 } \
         ELSE { CREATE person SET email = $e }"
    );
    assert_variables(&query, &[0_i64.into_value(), "taken".into_value()]);
}

#[test]
fn an_if_whose_condition_counts_a_subquery_creates_a_new_email_and_throws_on_a_taken_one() {
    run(async {
        let db = fresh().await?;
        db.query("CREATE person:taken SET email = 'taken@example.com'")
            .await?
            .check()?;

        let created = run_with_email(&db, sign_up().build()?, "new@example.com").await?;
        let emails: Vec<String> = db
            .query("$created.email")
            .bind(("created", created))
            .await?
            .check()?
            .take(0)?;
        assert_eq!(emails, vec!["new@example.com".to_string()]);

        let error = run_with_email(&db, sign_up().build()?, "taken@example.com")
            .await
            .err()
            .ok_or("a taken email didn't throw")?
            .to_string();
        assert!(error.contains("An error occurred: taken"), "{error}");

        let emails: Vec<String> =
            select_value(&db, "SELECT VALUE email FROM person ORDER BY email").await?;
        assert_eq!(
            emails,
            vec![
                "new@example.com".to_string(),
                "taken@example.com".to_string()
            ]
        );
        Ok(())
    });
}

#[test]
fn a_throw_message_built_with_string_concat_reaches_the_error() {
    run(async {
        let message = Expr::function(
            "string::concat",
            [
                Expr::value("email "),
                Expr::param("e"),
                Expr::value(" is taken"),
            ],
        );
        let query = If::when(Expr::param("e").eq("taken@example.com"))
            .then(Throw::new(message))
            .build()?;
        assert_eq!(
            query.sql(),
            "IF $e = $qb_0 { THROW string::concat($qb_1, $e, $qb_2) }"
        );
        assert_variables(
            &query,
            &[
                "taken@example.com".into_value(),
                "email ".into_value(),
                " is taken".into_value(),
            ],
        );
        let db = fresh().await?;
        let free = run_with_email(&db, query.clone(), "free@example.com").await?;
        assert_eq!(free, Value::None);
        let error = run_with_email(&db, query, "taken@example.com")
            .await
            .err()
            .ok_or("a taken email didn't throw")?
            .to_string();
        assert!(
            error.contains("An error occurred: email taken@example.com is taken"),
            "{error}"
        );
        Ok(())
    });
}

fn gone_or_delete_then_done() -> IfElse {
    If::when(Expr::param("found").is_none())
        .then(Expr::inline("gone"))
        .otherwise(
            Block::new()
                .statement(Delete::new(Expr::param("record")))
                .value("done"),
        )
}

/// `$found` and `$record` set by `LET`, then the `IF`: gives the `IF`'s
/// value and the persons left.
async fn gone_or_done(db: &Surreal<Db>, found: Expr) -> Result<(Value, Value), TestError> {
    let query = Batch::new()
        .statement(Let::new("found", found))
        .statement(Let::new("record", RecordId::new("person", "a")))
        .statement(gone_or_delete_then_done())
        .build()?;
    let (sql, variables) = query.into_parts();
    let value: Value = db.query(sql).bind(variables).await?.check()?.take(2)?;
    let persons: Value = select_value(db, "SELECT VALUE id FROM person ORDER BY id").await?;
    Ok((value, persons))
}

#[test]
fn a_branch_ending_in_a_value_renders_the_value_last() {
    let query = gone_or_delete_then_done().build().unwrap();
    assert_eq!(
        query.sql(),
        "IF $found IS NONE { 'gone' } ELSE { DELETE $record; $qb_0 }"
    );
    assert_variables(&query, &["done".into_value()]);
}

#[test]
fn a_branch_ending_in_a_value_returns_gone_for_none_and_deletes_then_returns_done_otherwise() {
    run(async {
        let db = seeded().await?;
        let (value, persons) = gone_or_done(&db, Expr::none()).await?;
        assert_eq!(value, "gone".into_value());
        assert_eq!(
            persons,
            vec![RecordId::new("person", "a"), RecordId::new("person", "b")].into_value()
        );

        let (value, persons) = gone_or_done(&db, Expr::value(true)).await?;
        assert_eq!(value, "done".into_value());
        assert_eq!(persons, vec![RecordId::new("person", "b")].into_value());
        Ok(())
    });
}

#[test]
fn a_block_of_one_value_renders_it_bound_and_returns_it() {
    run(async {
        let query = If::when(true).then(Block::new().value(1_i64)).build()?;
        assert_eq!(query.sql(), "IF $qb_0 { $qb_1 }");
        assert_variables(&query, &[true.into_value(), 1_i64.into_value()]);
        let db = fresh().await?;
        let value: i64 = fetch(&db, query).await?;
        assert_eq!(value, 1);
        Ok(())
    });
}

#[test]
fn values_and_statements_in_a_block_run_in_call_order_and_the_last_is_its_value() {
    run(async {
        let block = Block::new()
            .value("first")
            .statement(Create::new(RecordId::new("log", "one")))
            .value(2_i64)
            .statement(Update::new(account()).set("seen", true))
            .value("last");
        let query = If::when(true).then(block).build()?;
        assert_eq!(
            query.sql(),
            "IF $qb_0 { $qb_1; CREATE $qb_2; $qb_3; UPDATE $qb_4 SET seen = $qb_5; $qb_6 }"
        );
        let db = seeded().await?;
        let value: String = fetch(&db, query).await?;
        assert_eq!(value, "last");
        let seen: bool = select_value(&db, "SELECT VALUE seen FROM ONLY account:one").await?;
        assert!(seen);
        let logs: Vec<RecordId> = select_value(&db, "SELECT VALUE id FROM log").await?;
        assert_eq!(logs, vec![RecordId::new("log", "one")]);
        Ok(())
    });
}

#[test]
fn every_new_statement_runs_in_an_if_block_and_the_return_is_its_value() {
    run(async {
        let person = |key: &str| RecordId::new("person", key);
        let block = Block::new()
            .statement(Upsert::new(person("c")).set("n", 1_i64))
            .statement(Insert::into("person").value(Expr::object([("id", person("d"))])))
            .statement(Relate::new(person("c"), "knows", person("d")).set("year", 2020_i64))
            .statement(For::new(
                "n",
                vec![1_i64, 2, 3, 4],
                Block::new()
                    .statement(If::when(Expr::param("n").eq(2_i64)).then(Continue))
                    .statement(If::when(Expr::param("n").eq(4_i64)).then(Break))
                    .statement(Create::new("log").set("v", Expr::param("n"))),
            ))
            .statement(Sleep::new(Duration::from_millis(1)))
            .statement(Return::new("done"));
        let query = If::when(true).then(block).build()?;
        assert_eq!(
            query.sql(),
            "IF $qb_0 { UPSERT $qb_1 SET n = $qb_2; INSERT INTO person { id: $qb_3 }; \
             RELATE $qb_4->knows->$qb_5 SET year = $qb_6; \
             FOR $n IN $qb_7 { IF $n = $qb_8 { CONTINUE }; IF $n = $qb_9 { BREAK }; \
             CREATE log SET v = $n }; SLEEP 1ms; RETURN $qb_10 }"
        );
        assert_variables(
            &query,
            &[
                true.into_value(),
                person("c").into_value(),
                1_i64.into_value(),
                person("d").into_value(),
                person("c").into_value(),
                person("d").into_value(),
                2020_i64.into_value(),
                vec![1_i64, 2, 3, 4].into_value(),
                2_i64.into_value(),
                4_i64.into_value(),
                "done".into_value(),
            ],
        );

        let db = seeded().await?;
        let value: String = fetch(&db, query).await?;
        assert_eq!(value, "done");
        let n: i64 = select_value(&db, "SELECT VALUE n FROM ONLY person:c").await?;
        assert_eq!(n, 1);
        let edges: Vec<Value> =
            select_value(&db, "SELECT VALUE [in, out, year] FROM knows").await?;
        assert_eq!(
            edges,
            vec![
                vec![
                    person("c").into_value(),
                    person("d").into_value(),
                    2020_i64.into_value()
                ]
                .into_value()
            ]
        );
        let logged: Vec<i64> = select_value(&db, "SELECT VALUE v FROM log ORDER BY v").await?;
        assert_eq!(logged, vec![1, 3]);
        Ok(())
    });
}

#[test]
fn an_object_value_in_a_block_renders_bare_and_the_if_returns_it() {
    run(async {
        let query = If::when(true)
            .then(Block::new().value(Expr::object([("a", 1_i64)])))
            .build()?;
        assert_eq!(query.sql(), "IF $qb_0 { { a: $qb_1 } }");
        assert_variables(&query, &[true.into_value(), 1_i64.into_value()]);
        let value: Value = fetch(&fresh().await?, query).await?;
        assert_eq!(value, Value::Object(object! { a: 1_i64 }));
        Ok(())
    });
}
