use surrealdb::Surreal;
use surrealdb::engine::local::{Db, Mem};
use surrealdb::types::{RecordId, SurrealValue, Value};
use surrealdb_extra::query::{
    Block, Create, Expr, If, IfCondition, IfElse, Query, QueryError, Select, Selection, Throw,
    Update,
};

use crate::embedded_db::run;

type TestError = Box<dyn std::error::Error + Send + Sync>;

/// `account:one` with `empty = false`, and persons `a` (vip) and `b`.
async fn seeded() -> Result<Surreal<Db>, surrealdb::Error> {
    let db = Surreal::new::<Mem>(()).await?;
    db.use_ns("t").use_db("t").await?;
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

async fn fetch<T: SurrealValue>(db: &Surreal<Db>, query: Query) -> Result<T, TestError> {
    let (sql, variables) = query.into_parts();
    let value: Value = db.query(sql).bind(variables).await?.check()?.take(0)?;
    Ok(T::from_value(value)?)
}

async fn select_value<T: SurrealValue>(db: &Surreal<Db>, sql: &str) -> Result<T, TestError> {
    let value: Value = db.query(sql).await?.check()?.take(0)?;
    Ok(T::from_value(value)?)
}

fn account() -> RecordId {
    RecordId::new("account", "one")
}

fn assert_variables(query: &Query, expected: &[Value]) {
    assert_eq!(query.variables().len(), expected.len(), "{}", query.sql());
    for (number, value) in expected.iter().enumerate() {
        assert_eq!(
            query.variables().get(&format!("qb_{number}")),
            Some(value),
            "qb_{number} in {}",
            query.sql()
        );
    }
}

fn section_6_example() -> IfElse {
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
fn the_section_6_example_renders_exactly_with_its_variables_in_order() {
    let query = section_6_example().build().unwrap();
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
fn the_section_6_example_takes_each_branch_on_the_database() {
    run(async {
        let db = seeded().await?;
        let query = || section_6_example().build();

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
        matches!(&error, QueryError::ReservedPrefix { name, .. } if name == "qb_0"),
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
