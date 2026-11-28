use std::collections::HashMap;

use surrealdb::Surreal;
use surrealdb::engine::local::Db;
use surrealdb::types::{RecordId, SurrealValue, Value};
use surrealdb_extra::query::{
    Block, Create, Delete, Expr, If, Let, OpenTransaction, Order, Query, Raw, Select, Throw,
    Transaction, Update,
};

use crate::embedded_db::{TestError, fresh, run, select_value};

/// `account:tobie` with a balance of 500, and no person.
async fn seeded() -> Result<Surreal<Db>, surrealdb::Error> {
    let db = fresh().await?;
    db.query("DEFINE TABLE person; CREATE account:tobie SET balance = 500;")
        .await?
        .check()?;
    Ok(db)
}

/// Runs the query and gives back its number of results and each failed
/// result's error text, by result index.
async fn errors_of(
    db: &Surreal<Db>, query: Query,
) -> Result<(usize, HashMap<usize, String>), TestError> {
    let (sql, variables) = query.into_parts();
    let mut response = db.query(sql).bind(variables).await?;
    let count = response.num_statements();
    let errors = response
        .take_errors()
        .into_iter()
        .map(|(index, error)| (index, error.to_string()))
        .collect();
    Ok((count, errors))
}

/// Creates a person and takes 100 from the account.
fn transfer() -> OpenTransaction {
    Transaction::begin()
        .statement(Create::new(RecordId::new("person", "tobie")).set("name", "Tobie"))
        .statement(Update::new(RecordId::new("account", "tobie")).set_subtract("balance", 100))
}

async fn person_count(db: &Surreal<Db>) -> Result<i64, TestError> {
    select_value(db, "RETURN count(SELECT * FROM person)").await
}

async fn balance(db: &Surreal<Db>) -> Result<i64, TestError> {
    select_value(db, "RETURN account:tobie.balance").await
}

#[test]
fn a_committed_transaction_renders_one_numbering_and_keeps_its_changes() {
    run(async {
        let query = transfer().commit().build()?;
        assert_eq!(
            query.sql(),
            "BEGIN TRANSACTION; CREATE $qb_0 SET name = $qb_1; \
             UPDATE $qb_2 SET balance -= $qb_3; COMMIT TRANSACTION;"
        );
        let variables = query.variables();
        assert_eq!(variables.len(), 4);
        assert_eq!(
            variables.get("qb_0"),
            Some(&RecordId::new("person", "tobie").into_value())
        );
        assert_eq!(variables.get("qb_1"), Some(&"Tobie".into_value()));
        assert_eq!(
            variables.get("qb_2"),
            Some(&RecordId::new("account", "tobie").into_value())
        );
        assert_eq!(variables.get("qb_3"), Some(&100_i64.into_value()));

        let db = seeded().await?;
        let (count, errors) = errors_of(&db, query).await?;
        assert_eq!(count, 4, "BEGIN and COMMIT are results too");
        assert!(errors.is_empty(), "{errors:?}");
        assert_eq!(person_count(&db).await?, 1);
        assert_eq!(
            select_value::<String>(&db, "RETURN person:tobie.name").await?,
            "Tobie"
        );
        assert_eq!(balance(&db).await?, 400);
        Ok(())
    });
}

#[test]
fn statement_n_is_result_n_plus_one() {
    run(async {
        let query = Transaction::begin()
            .statement(Expr::value(10_i64))
            .statement(Expr::value(20_i64))
            .commit()
            .build()?;
        let db = seeded().await?;
        let (sql, variables) = query.into_parts();
        let mut response = db.query(sql).bind(variables).await?.check()?;
        assert_eq!(response.num_statements(), 4);
        let first: Value = response.take(1)?;
        let second: Value = response.take(2)?;
        assert_eq!(first, 10_i64.into_value());
        assert_eq!(second, 20_i64.into_value());
        Ok(())
    });
}

#[test]
fn a_cancelled_transaction_keeps_nothing_and_its_statements_are_not_executed() {
    run(async {
        let query = transfer().cancel().build()?;
        assert_eq!(
            query.sql(),
            "BEGIN TRANSACTION; CREATE $qb_0 SET name = $qb_1; \
             UPDATE $qb_2 SET balance -= $qb_3; CANCEL TRANSACTION;"
        );
        let db = seeded().await?;
        let (_, errors) = errors_of(&db, query).await?;
        for index in [1, 2] {
            let error = errors.get(&index).ok_or("an inner result succeeded")?;
            assert!(error.contains("cancelled transaction"), "{error}");
        }
        assert_eq!(person_count(&db).await?, 0);
        assert_eq!(balance(&db).await?, 500);
        Ok(())
    });
}

#[test]
fn an_empty_transaction_renders_begin_and_commit_and_runs() {
    run(async {
        let query = Transaction::begin().commit().build()?;
        assert_eq!(query.sql(), "BEGIN TRANSACTION; COMMIT TRANSACTION;");
        assert!(query.variables().is_empty());
        let (_, errors) = errors_of(&seeded().await?, query).await?;
        assert!(errors.is_empty(), "{errors:?}");

        let query = Transaction::begin().cancel().build()?;
        assert_eq!(query.sql(), "BEGIN TRANSACTION; CANCEL TRANSACTION;");
        let (_, errors) = errors_of(&seeded().await?, query).await?;
        assert!(errors.is_empty(), "{errors:?}");
        Ok(())
    });
}

#[test]
fn a_throw_in_a_taken_if_branch_fails_the_transaction_and_discards_the_write() {
    run(async {
        let query = Transaction::begin()
            .statement(Update::new(RecordId::new("account", "tobie")).set_subtract("balance", 600))
            .statement(
                If::when(
                    Expr::value(RecordId::new("account", "tobie"))
                        .part("balance")
                        .lt(0_i64),
                )
                .then(Throw::new("insufficient funds")),
            )
            .commit()
            .build()?;
        assert_eq!(
            query.sql(),
            "BEGIN TRANSACTION; UPDATE $qb_0 SET balance -= $qb_1; \
             IF $qb_2.balance < $qb_3 { THROW $qb_4 }; COMMIT TRANSACTION;"
        );
        let db = seeded().await?;
        let (_, errors) = errors_of(&db, query).await?;
        assert_eq!(balance(&db).await?, 500);
        let thrown = errors.get(&2).ok_or("the IF succeeded")?;
        assert!(thrown.contains("An error occurred:"), "{thrown}");
        assert!(thrown.contains("insufficient funds"), "{thrown}");
        let write = errors.get(&1).ok_or("the UPDATE succeeded")?;
        assert!(write.contains("not executed"), "{write}");
        Ok(())
    });
}

#[test]
fn a_let_and_a_statement_using_it_run_with_one_numbering() {
    run(async {
        let query = Transaction::begin()
            .statement(Let::new("amount", 100))
            .statement(
                Update::new(RecordId::new("account", "tobie"))
                    .set_subtract("balance", Expr::param("amount")),
            )
            .statement(Create::new(RecordId::new("person", "tobie")).set("name", "Tobie"))
            .commit()
            .build()?;
        assert_eq!(
            query.sql(),
            "BEGIN TRANSACTION; LET $amount = $qb_0; \
             UPDATE $qb_1 SET balance -= $amount; \
             CREATE $qb_2 SET name = $qb_3; COMMIT TRANSACTION;"
        );
        assert_eq!(query.variables().len(), 4);
        let db = seeded().await?;
        let (count, errors) = errors_of(&db, query).await?;
        assert_eq!(count, 5, "the LET takes a result");
        assert!(errors.is_empty(), "{errors:?}");
        assert_eq!(balance(&db).await?, 400);
        assert_eq!(person_count(&db).await?, 1);
        Ok(())
    });
}

#[test]
fn a_select_and_a_raw_statement_render_bare_and_run() {
    run(async {
        let query = Transaction::begin()
            .statement(
                Select::value(Expr::field("balance")).from(RecordId::new("account", "tobie")),
            )
            .statement(Raw::new("RETURN $x").bind("x", 7))
            .commit()
            .build()?;
        assert_eq!(
            query.sql(),
            "BEGIN TRANSACTION; SELECT VALUE balance FROM $qb_0; RETURN $x; COMMIT TRANSACTION;"
        );
        let db = seeded().await?;
        let (sql, variables) = query.into_parts();
        let mut response = db.query(sql).bind(variables).await?.check()?;
        let balances: Vec<i64> = response.take(1)?;
        let returned: Value = response.take(2)?;
        assert_eq!(balances, vec![500]);
        assert_eq!(returned, 7_i64.into_value());
        Ok(())
    });
}

#[test]
fn a_failing_statement_fails_the_whole_transaction() {
    run(async {
        let query = transfer()
            .statement(Raw::new("CREATE person:tobie SET name = 'again'"))
            .commit()
            .build()?;
        let db = seeded().await?;
        let (_, errors) = errors_of(&db, query).await?;
        assert!(errors.contains_key(&3), "{errors:?}");
        assert_eq!(person_count(&db).await?, 0);
        assert_eq!(balance(&db).await?, 500);
        Ok(())
    });
}

#[test]
fn transaction_types_are_clone_send_and_sync_with_redacted_debug() {
    fn assert_traits<T: Clone + Send + Sync + std::fmt::Debug>() {}
    assert_traits::<OpenTransaction>();
    assert_traits::<Transaction>();

    let open = Transaction::begin().statement(Throw::new("hunter2"));
    let debug = format!("{open:?}");
    assert!(debug.contains("<redacted>"), "{debug}");
    assert!(!debug.contains("hunter2"), "{debug}");
    let debug = format!("{:?}", open.commit());
    assert!(debug.contains("<redacted>"), "{debug}");
    assert!(!debug.contains("hunter2"), "{debug}");
}

/// `account:a` with a balance of 100 and `account:b` with 0, and no transfer.
async fn two_accounts() -> Result<Surreal<Db>, surrealdb::Error> {
    let db = fresh().await?;
    db.query(
        "DEFINE TABLE transfer; CREATE account:a SET balance = 100; \
         CREATE account:b SET balance = 0;",
    )
    .await?
    .check()?;
    Ok(db)
}

/// Moves `amount` from `account:a` to `account:b` and records the transfer,
/// or throws when `account:a` holds less than `amount`.
fn guarded_transfer(amount: i64) -> Transaction {
    let from = RecordId::new("account", "a");
    let to = RecordId::new("account", "b");
    Transaction::begin()
        .statement(Let::new("amount", amount))
        .statement(Let::new(
            "bal",
            Select::value(Expr::field("balance")).from_only(from.clone()),
        ))
        .statement(
            If::when(Expr::param("bal").lt(Expr::param("amount")))
                .then(Throw::new("insufficient funds"))
                .otherwise(
                    Block::new()
                        .statement(
                            Update::new(from.clone())
                                .set_subtract("balance", Expr::param("amount")),
                        )
                        .statement(
                            Update::new(to.clone()).set_add("balance", Expr::param("amount")),
                        )
                        .statement(
                            Create::new("transfer")
                                .set("amount", Expr::param("amount"))
                                .set("from", from)
                                .set("to", to),
                        ),
                ),
        )
        .commit()
}

async fn balances(db: &Surreal<Db>) -> Result<(i64, i64), TestError> {
    let a = select_value(db, "RETURN account:a.balance").await?;
    let b = select_value(db, "RETURN account:b.balance").await?;
    Ok((a, b))
}

#[test]
fn a_guarded_transfer_renders_the_let_the_if_and_the_else_block() {
    let query = guarded_transfer(30).build().unwrap();
    assert_eq!(
        query.sql(),
        "BEGIN TRANSACTION; LET $amount = $qb_0; \
         LET $bal = (SELECT VALUE balance FROM ONLY $qb_1); \
         IF $bal < $amount { THROW $qb_2 } ELSE { \
         UPDATE $qb_3 SET balance -= $amount; \
         UPDATE $qb_4 SET balance += $amount; \
         CREATE transfer SET amount = $amount, `from` = $qb_5, `to` = $qb_6 }; \
         COMMIT TRANSACTION;"
    );
    let variables = query.variables();
    assert_eq!(variables.len(), 7);
    assert_eq!(variables.get("qb_0"), Some(&30_i64.into_value()));
    for name in ["qb_1", "qb_3", "qb_5"] {
        assert_eq!(
            variables.get(name),
            Some(&RecordId::new("account", "a").into_value()),
            "{name}"
        );
    }
    for name in ["qb_4", "qb_6"] {
        assert_eq!(
            variables.get(name),
            Some(&RecordId::new("account", "b").into_value()),
            "{name}"
        );
    }
    assert_eq!(
        variables.get("qb_2"),
        Some(&"insufficient funds".into_value())
    );
}

#[test]
fn a_guarded_transfer_with_enough_balance_moves_the_amount_and_records_it() {
    run(async {
        let db = two_accounts().await?;
        let (count, errors) = errors_of(&db, guarded_transfer(30).build()?).await?;
        assert_eq!(count, 5);
        assert!(errors.is_empty(), "{errors:?}");
        assert_eq!(balances(&db).await?, (70, 30));
        let amounts: Vec<i64> = select_value(&db, "SELECT VALUE amount FROM transfer").await?;
        assert_eq!(amounts, vec![30]);
        let sources: Vec<RecordId> = select_value(&db, "SELECT VALUE from FROM transfer").await?;
        assert_eq!(sources, vec![RecordId::new("account", "a")]);
        let targets: Vec<RecordId> = select_value(&db, "SELECT VALUE to FROM transfer").await?;
        assert_eq!(targets, vec![RecordId::new("account", "b")]);
        Ok(())
    });
}

#[test]
fn a_guarded_transfer_without_enough_balance_throws_and_changes_nothing() {
    run(async {
        let db = two_accounts().await?;
        let (count, errors) = errors_of(&db, guarded_transfer(150).build()?).await?;
        assert_eq!(count, 5);
        let thrown = errors.get(&3).ok_or("the IF succeeded")?;
        assert!(thrown.contains("insufficient funds"), "{thrown}");
        assert_eq!(balances(&db).await?, (100, 0));
        let transfers: i64 = select_value(&db, "RETURN count(SELECT * FROM transfer)").await?;
        assert_eq!(transfers, 0);
        Ok(())
    });
}

#[test]
fn a_filtered_ordered_limited_select_in_a_transaction_sees_its_own_write_at_result_two() {
    run(async {
        let query = Transaction::begin()
            .statement(
                Create::new(RecordId::new("person", "dan"))
                    .set("name", "Dan")
                    .set("age", 40),
            )
            .statement(
                Select::value(Expr::field("name"))
                    .from("person")
                    .condition(Expr::field("age").gte(18))
                    .order(Order::by("age").desc())
                    .limit(2),
            )
            .commit()
            .build()?;
        assert_eq!(
            query.sql(),
            "BEGIN TRANSACTION; CREATE $qb_0 SET name = $qb_1, age = $qb_2; \
             SELECT VALUE name FROM person WHERE age >= $qb_3 ORDER BY age DESC LIMIT 2; \
             COMMIT TRANSACTION;"
        );
        assert_eq!(query.variables().len(), 4);
        assert_eq!(query.variables().get("qb_3"), Some(&18_i64.into_value()));

        let db = fresh().await?;
        db.query(
            "CREATE person:ann SET name = 'Ann', age = 30; \
             CREATE person:bob SET name = 'Bob', age = 12; \
             CREATE person:cat SET name = 'Cat', age = 25;",
        )
        .await?
        .check()?;
        let (sql, variables) = query.into_parts();
        let mut response = db.query(sql).bind(variables).await?.check()?;
        assert_eq!(response.num_statements(), 4);
        let names: Vec<String> = response.take(2)?;
        assert_eq!(names, vec!["Dan".to_owned(), "Ann".to_owned()]);
        Ok(())
    });
}

#[test]
fn a_delete_in_the_taken_if_branch_of_a_transaction_removes_only_the_matching_rows() {
    run(async {
        let query = Transaction::begin()
            .statement(Let::new("limit", 18))
            .statement(
                If::when(Expr::param("limit").gt(0_i64))
                    .then(
                        Delete::new("person")
                            .condition(Expr::field("age").lt(Expr::param("limit"))),
                    )
                    .otherwise(Delete::new("person")),
            )
            .statement(
                Select::value(Expr::field("name"))
                    .from("person")
                    .order(Order::by("name").asc()),
            )
            .commit()
            .build()?;
        assert_eq!(
            query.sql(),
            "BEGIN TRANSACTION; LET $limit = $qb_0; \
             IF $limit > $qb_1 { DELETE person WHERE age < $limit } ELSE { DELETE person }; \
             SELECT VALUE name FROM person ORDER BY name ASC; COMMIT TRANSACTION;"
        );
        assert_eq!(query.variables().len(), 2);
        assert_eq!(query.variables().get("qb_0"), Some(&18_i64.into_value()));
        assert_eq!(query.variables().get("qb_1"), Some(&0_i64.into_value()));

        let db = fresh().await?;
        db.query(
            "CREATE person:ann SET name = 'Ann', age = 30; \
             CREATE person:bob SET name = 'Bob', age = 12; \
             CREATE person:cat SET name = 'Cat', age = 5;",
        )
        .await?
        .check()?;
        let (sql, variables) = query.into_parts();
        let mut response = db.query(sql).bind(variables).await?.check()?;
        let names: Vec<String> = response.take(3)?;
        assert_eq!(names, vec!["Ann".to_owned()]);
        let left: Vec<String> = select_value(&db, "SELECT VALUE name FROM person").await?;
        assert_eq!(left, vec!["Ann".to_owned()]);
        Ok(())
    });
}
