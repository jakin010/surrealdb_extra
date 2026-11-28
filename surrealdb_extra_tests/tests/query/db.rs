use std::sync::Arc;

use surrealdb::Surreal;
use surrealdb::engine::local::Db;
use surrealdb::types::{RecordId, SurrealValue, Value};
use surrealdb_extra::query::{
    Batch, BuildOptions, Create, Delete, Expr, If, Let, Query, QueryError, Select, Throw,
    Transaction, Update,
};

use crate::embedded_db::{TestError, fresh, run, select_value};

/// `person:tobie`, aged 30.
async fn seeded() -> Result<Surreal<Db>, surrealdb::Error> {
    let db = fresh().await?;
    db.query("CREATE person:tobie SET name = 'Tobie', age = 30;")
        .await?
        .check()?;
    Ok(db)
}

fn tobie() -> RecordId {
    RecordId::new("person", "tobie")
}

#[test]
fn a_built_query_runs_through_query_db_with_its_variables_bound() {
    run(async {
        let db = seeded().await?;
        let query = Select::value(Expr::field("name"))
            .from("person")
            .condition(Expr::field("age").eq(30_i64))
            .build()?;
        let names: Vec<String> = query.db(&db).await?.check()?.take(0)?;
        assert_eq!(names, ["Tobie"]);
        Ok(())
    });
}

#[test]
fn the_sdk_query_from_db_can_chain_more_queries_and_bindings() {
    run(async {
        let db = fresh().await?;
        let mut response = Let::new("x", 1_i64)
            .db(&db)?
            .query("RETURN $x + $extra")
            .bind(("extra", 2_i64))
            .await?
            .check()?;
        let sum: Option<i64> = response.take(1)?;
        assert_eq!(sum, Some(3));
        Ok(())
    });
}

#[test]
fn select_runs_through_db() {
    run(async {
        let db = seeded().await?;
        let ages: Vec<i64> = Select::value(Expr::field("age"))
            .from(tobie())
            .db(&db)?
            .await?
            .check()?
            .take(0)?;
        assert_eq!(ages, [30]);
        Ok(())
    });
}

#[test]
fn create_runs_through_db() {
    run(async {
        let db = fresh().await?;
        Create::new(RecordId::new("person", "jaime"))
            .set("name", "Jaime")
            .db(&db)?
            .await?
            .check()?;
        let name: String = select_value(&db, "RETURN person:jaime.name").await?;
        assert_eq!(name, "Jaime");
        Ok(())
    });
}

#[test]
fn update_runs_through_db() {
    run(async {
        let db = seeded().await?;
        Update::new(tobie())
            .set("age", 31_i64)
            .db(&db)?
            .await?
            .check()?;
        let age: i64 = select_value(&db, "RETURN person:tobie.age").await?;
        assert_eq!(age, 31);
        Ok(())
    });
}

#[test]
fn delete_runs_through_db() {
    run(async {
        let db = seeded().await?;
        Delete::new(tobie()).db(&db)?.await?.check()?;
        let count: i64 = select_value(&db, "RETURN count(SELECT * FROM person)").await?;
        assert_eq!(count, 0);
        Ok(())
    });
}

#[test]
fn let_runs_through_db_and_takes_a_result_slot() {
    run(async {
        let db = fresh().await?;
        let mut response = Let::new("limit", 5_i64).db(&db)?.await?.check()?;
        assert_eq!(response.num_statements(), 1);
        let value: Value = response.take(0)?;
        assert_eq!(value, Value::None);
        Ok(())
    });
}

#[test]
fn if_runs_through_db() {
    run(async {
        let db = fresh().await?;
        let value: Option<String> = If::when(Expr::value(1_i64).lt(2_i64))
            .then(Expr::value("smaller"))
            .db(&db)?
            .await?
            .check()?
            .take(0)?;
        assert_eq!(value.as_deref(), Some("smaller"));
        Ok(())
    });
}

#[test]
fn if_else_runs_through_db() {
    run(async {
        let db = fresh().await?;
        let value: Option<String> = If::when(false)
            .then(Expr::value("then"))
            .otherwise(Expr::value("otherwise"))
            .db(&db)?
            .await?
            .check()?
            .take(0)?;
        assert_eq!(value.as_deref(), Some("otherwise"));
        Ok(())
    });
}

#[test]
fn throw_runs_through_db_and_fails_with_its_message() {
    run(async {
        let db = fresh().await?;
        let mut response = Throw::new("insufficient funds").db(&db)?.await?;
        let errors = response.take_errors();
        let message = errors.get(&0).map(ToString::to_string);
        assert!(
            message
                .as_deref()
                .is_some_and(|text| text.contains("insufficient funds")),
            "unexpected error: {message:?}"
        );
        Ok(())
    });
}

#[test]
fn batch_runs_through_db_with_one_result_per_statement() {
    run(async {
        let db = fresh().await?;
        let mut response = Batch::new()
            .statement(Create::new(RecordId::new("person", "jaime")).set("age", 40_i64))
            .statement(Select::value(Expr::field("age")).from("person"))
            .db(&db)?
            .await?
            .check()?;
        assert_eq!(response.num_statements(), 2);
        let ages: Vec<i64> = response.take(1)?;
        assert_eq!(ages, [40]);
        Ok(())
    });
}

#[test]
fn transaction_runs_through_db_with_begin_as_result_zero() {
    run(async {
        let db = seeded().await?;
        let mut response = Transaction::begin()
            .statement(Update::new(tobie()).set("age", 32_i64))
            .statement(Select::value(Expr::field("age")).from(tobie()))
            .commit()
            .db(&db)?
            .await?
            .check()?;
        let ages: Vec<i64> = response.take(2)?;
        assert_eq!(ages, [32]);
        let age: i64 = select_value(&db, "RETURN person:tobie.age").await?;
        assert_eq!(age, 32);
        Ok(())
    });
}

#[test]
fn db_returns_the_build_error_without_sending_anything() {
    run(async {
        let db = fresh().await?;
        let error = Batch::new().db(&db).err();
        assert!(
            matches!(error, Some(QueryError::EmptyBatch { .. })),
            "{error:?}"
        );
        Ok(())
    });
}

async fn delete_nothing(db: &Surreal<Db>) -> surrealdb::Result<Option<i64>> {
    let mut response = Delete::new(Vec::<RecordId>::new()).db(db)?.await?;
    response.take(0)
}

#[test]
fn question_mark_turns_a_build_error_into_the_sdk_error() {
    run(async {
        let db = fresh().await?;
        let error: Option<surrealdb_extra::types::Error> = delete_nothing(&db).await.err();
        let expected = surrealdb_extra::types::Error::from(
            Delete::new(Vec::<RecordId>::new()).build().unwrap_err(),
        );
        assert_eq!(
            error.as_ref().map(ToString::to_string),
            Some(expected.to_string())
        );
        assert!(
            error
                .as_ref()
                .is_some_and(|error| error.to_string().contains("empty")),
            "unexpected error: {error:?}"
        );
        Ok(())
    });
}

#[test]
fn db_takes_a_client_behind_a_deref_such_as_an_arc() {
    run(async {
        let db: Arc<Surreal<Db>> = Arc::new(seeded().await?);
        let ages: Vec<i64> = Select::value(Expr::field("age"))
            .from(tobie())
            .db(&db)?
            .await?
            .check()?
            .take(0)?;
        assert_eq!(ages, [30]);
        Ok(())
    });
}

#[test]
fn an_update_through_db_transaction_is_kept_after_commit() {
    run(async {
        let db = seeded().await?;
        let transaction = db.clone().begin().await?;
        Update::new(tobie())
            .set_subtract("age", 5_i64)
            .db_transaction(&transaction)?
            .await?
            .check()?;
        let ages: Vec<i64> = Select::value(Expr::field("age"))
            .from(tobie())
            .db_transaction(&transaction)?
            .await?
            .check()?
            .take(0)?;
        assert_eq!(ages, [25]);
        transaction.commit().await?;
        let age: i64 = select_value(&db, "RETURN person:tobie.age").await?;
        assert_eq!(age, 25);
        Ok(())
    });
}

#[test]
fn an_update_through_db_transaction_is_undone_by_cancel() {
    run(async {
        let db = seeded().await?;
        let transaction = db.clone().begin().await?;
        Update::new(tobie())
            .set("age", 99_i64)
            .db_transaction(&transaction)?
            .await?
            .check()?;
        transaction.cancel().await?;
        let age: i64 = select_value(&db, "RETURN person:tobie.age").await?;
        assert_eq!(age, 30);
        Ok(())
    });
}

#[test]
fn a_built_query_runs_through_query_db_transaction_and_can_chain_more() {
    run(async {
        let db = fresh().await?;
        let transaction = db.clone().begin().await?;
        let mut response = Let::new("x", 1_i64)
            .build()?
            .db_transaction(&transaction)
            .query("RETURN $x + $extra")
            .bind(("extra", 2_i64))
            .await?
            .check()?;
        let sum: Option<i64> = response.take(1)?;
        assert_eq!(sum, Some(3));
        transaction.cancel().await?;
        Ok(())
    });
}

#[test]
fn db_transaction_returns_the_build_error_without_sending_anything() {
    run(async {
        let db = fresh().await?;
        let transaction = db.clone().begin().await?;
        let error = Batch::new().db_transaction(&transaction).err();
        assert!(
            matches!(error, Some(QueryError::EmptyBatch { .. })),
            "{error:?}"
        );
        transaction.cancel().await?;
        Ok(())
    });
}

#[test]
fn every_builder_runs_through_db_transaction() {
    run(async {
        let db = seeded().await?;
        let transaction = db.clone().begin().await?;
        let jaime = RecordId::new("person", "jaime");
        Create::new(jaime.clone())
            .set("age", 40_i64)
            .db_transaction(&transaction)?
            .await?
            .check()?;
        Delete::new(tobie())
            .db_transaction(&transaction)?
            .await?
            .check()?;
        Let::new("limit", 5_i64)
            .db_transaction(&transaction)?
            .await?
            .check()?;
        let then: Option<String> = If::when(true)
            .then(Expr::value("then"))
            .db_transaction(&transaction)?
            .await?
            .check()?
            .take(0)?;
        assert_eq!(then.as_deref(), Some("then"));
        let otherwise: Option<String> = If::when(false)
            .then(Expr::value("then"))
            .otherwise(Expr::value("otherwise"))
            .db_transaction(&transaction)?
            .await?
            .check()?
            .take(0)?;
        assert_eq!(otherwise.as_deref(), Some("otherwise"));
        let ages: Vec<i64> = Batch::new()
            .statement(Update::new(jaime).set("age", 41_i64))
            .statement(Select::value(Expr::field("age")).from("person"))
            .db_transaction(&transaction)?
            .await?
            .check()?
            .take(1)?;
        assert_eq!(ages, [41]);
        transaction.commit().await?;
        let ages: Vec<i64> = select_value(&db, "SELECT VALUE age FROM person").await?;
        assert_eq!(ages, [41]);
        Ok(())
    });
}

/// The names of people with this age.
fn names_aged(age: i64, options: BuildOptions) -> Result<Query, QueryError> {
    Select::value(Expr::field("name"))
        .from("person")
        .condition(Expr::field("age").eq(age))
        .build_with(options)
}

/// Sends `first` with `second` chained on the same SDK call, and gives back
/// both results.
async fn chained(
    db: &Surreal<Db>, first: Query, second: Query,
) -> Result<(Vec<String>, Vec<String>), TestError> {
    let (sql, variables) = second.into_parts();
    let mut response = first.db(db).query(sql).bind(variables).await?.check()?;
    Ok((response.take(0)?, response.take(1)?))
}

#[test]
fn two_queries_chained_on_one_sdk_call_clash_by_default_and_each_get_their_rows_with_a_prefix() {
    run(async {
        let db = seeded().await?;
        db.query("CREATE person:jaime SET name = 'Jaime', age = 40;")
            .await?
            .check()?;

        let first = names_aged(30, BuildOptions::new())?;
        let second = names_aged(40, BuildOptions::new())?;
        assert_eq!(first.sql(), second.sql());
        assert_eq!(
            first.sql(),
            "SELECT VALUE name FROM person WHERE age = $qb_0"
        );
        assert_eq!(first.variables().get("qb_0"), Some(&30_i64.into_value()));
        assert_eq!(second.variables().get("qb_0"), Some(&40_i64.into_value()));
        let clashing = chained(&db, first, second).await?;
        assert_eq!(
            clashing,
            (vec!["Jaime".to_string()], vec!["Jaime".to_string()])
        );

        let first = names_aged(30, BuildOptions::new().prefix("a"))?;
        let second = names_aged(40, BuildOptions::new().prefix("b"))?;
        assert_eq!(
            first.sql(),
            "SELECT VALUE name FROM person WHERE age = $a_0"
        );
        assert_eq!(
            second.sql(),
            "SELECT VALUE name FROM person WHERE age = $b_0"
        );
        assert_eq!(first.variables().get("a_0"), Some(&30_i64.into_value()));
        assert_eq!(second.variables().get("b_0"), Some(&40_i64.into_value()));
        let prefixed = chained(&db, first, second).await?;
        assert_eq!(
            prefixed,
            (vec!["Tobie".to_string()], vec!["Jaime".to_string()])
        );
        Ok(())
    });
}
