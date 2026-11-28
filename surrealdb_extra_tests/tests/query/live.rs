use std::time::Duration;

use futures::StreamExt;
use surrealdb::Notification;
use surrealdb::Surreal;
use surrealdb::engine::local::Db;
use surrealdb::method::QueryStream;
use surrealdb::types::{Action, Uuid, Value};
use surrealdb_extra::query::{
    Batch, Expr, Kill, Let, Live, QueryError, Selection, TableRef, Transaction,
};

use crate::embedded_db::{TestError, assert_variables, fresh, run};

const WAIT: Duration = Duration::from_secs(5);

/// A database where the `person` table exists.
async fn with_person_table() -> Result<Surreal<Db>, surrealdb::Error> {
    let db = fresh().await?;
    db.query("DEFINE TABLE person SCHEMALESS;").await?.check()?;
    Ok(db)
}

/// The next notification, or an error when none comes within `WAIT`.
async fn next_notification(
    stream: &mut QueryStream<Notification<Value>>,
) -> Result<Notification<Value>, TestError> {
    match tokio::time::timeout(WAIT, stream.next()).await {
        Ok(Some(notification)) => Ok(notification?),
        Ok(None) => Err("the live stream ended".into()),
        Err(_) => Err("no notification within the timeout".into()),
    }
}

/// The error of a sent query: the SDK reports a failed `LIVE` from the
/// request itself, and other failures from `check`.
fn run_error(
    response: Result<surrealdb::IndexedResults, surrealdb::Error>,
) -> Option<surrealdb::Error> {
    match response {
        Err(error) => Some(error),
        Ok(response) => response.check().err(),
    }
}

fn field<'a>(data: &'a Value, name: &str) -> Option<&'a Value> {
    match data {
        Value::Object(object) => object.get(name),
        _ => None,
    }
}

#[test]
fn a_live_query_streams_a_created_record_and_kill_ends_it() {
    run(async {
        let db = with_person_table().await?;
        let mut response = Live::all().from("person").db(&db)?.await?;
        let mut stream = response.stream::<Notification<Value>>(0)?;

        db.query("CREATE person:tobie SET name = 'Tobie';")
            .await?
            .check()?;
        let notification = next_notification(&mut stream).await?;
        assert_eq!(notification.action, Action::Create);
        assert_eq!(
            field(&notification.data, "name"),
            Some(&Value::from_t("Tobie".to_owned()))
        );

        let kill = Kill::new(notification.query_id).build()?;
        assert_eq!(kill.sql(), "KILL $qb_0");
        assert_variables(&kill, &[Value::Uuid(notification.query_id)]);
        Kill::new(notification.query_id).db(&db)?.await?.check()?;

        db.query("CREATE person:jaime SET name = 'Jaime';")
            .await?
            .check()?;
        match tokio::time::timeout(Duration::from_millis(500), stream.next()).await {
            Err(_) | Ok(None) => {}
            Ok(Some(after)) => {
                let after = after?;
                assert_eq!(after.action, Action::Killed, "{after:?}");
            }
        }
        Ok(())
    });
}

#[test]
fn kill_of_a_parameter_ends_the_live_query() {
    run(async {
        let db = with_person_table().await?;
        let mut response = Live::all().from("person").db(&db)?.await?;
        let mut stream = response.stream::<Notification<Value>>(0)?;

        db.query("CREATE person:tobie;").await?.check()?;
        let notification = next_notification(&mut stream).await?;
        assert_eq!(notification.action, Action::Create);

        let kill = Kill::param("id").build()?;
        assert_eq!(kill.sql(), "KILL $id");
        assert!(kill.variables().is_empty());
        Kill::param("id")
            .db(&db)?
            .bind(("id", notification.query_id))
            .await?
            .check()?;

        db.query("CREATE person:jaime;").await?.check()?;
        match tokio::time::timeout(Duration::from_millis(500), stream.next()).await {
            Err(_) | Ok(None) => {}
            Ok(Some(after)) => {
                let after = after?;
                assert_eq!(after.action, Action::Killed, "{after:?}");
            }
        }
        Ok(())
    });
}

#[test]
fn a_live_query_streams_create_update_and_delete_in_order() {
    run(async {
        let db = with_person_table().await?;
        let mut response = Live::all().from("person").db(&db)?.await?;
        let mut stream = response.stream::<Notification<Value>>(0)?;

        db.query("CREATE person:tobie SET name = 'Tobie';")
            .await?
            .check()?;
        db.query("UPDATE person:tobie SET name = 'Tobias';")
            .await?
            .check()?;
        db.query("DELETE person:tobie;").await?.check()?;

        let created = next_notification(&mut stream).await?;
        assert_eq!(created.action, Action::Create);
        assert_eq!(
            field(&created.data, "name"),
            Some(&Value::from_t("Tobie".to_owned()))
        );

        let updated = next_notification(&mut stream).await?;
        assert_eq!(updated.action, Action::Update);
        assert_eq!(updated.query_id, created.query_id);
        assert_eq!(
            field(&updated.data, "name"),
            Some(&Value::from_t("Tobias".to_owned()))
        );

        let deleted = next_notification(&mut stream).await?;
        assert_eq!(deleted.action, Action::Delete);
        assert_eq!(deleted.query_id, created.query_id);
        assert_eq!(field(&deleted.data, "id"), field(&created.data, "id"));
        Ok(())
    });
}

#[test]
fn the_section_6_example_streams_only_matching_records_with_fetched_links() {
    run(async {
        let db = with_person_table().await?;
        db.query("CREATE person:friend SET name = 'Friend';")
            .await?
            .check()?;
        let query = Live::fields([Selection::field("name"), Selection::field("friend")])
            .from("person")
            .condition(Expr::field("age").gte(18))
            .fetch(["friend"]);
        let built = query.clone().build()?;
        assert_eq!(
            built.sql(),
            "LIVE SELECT name, friend FROM person WHERE age >= $qb_0 FETCH friend"
        );
        assert_variables(&built, &[Value::from_t(18_i64)]);
        let mut response = query.db(&db)?.await?;
        let mut stream = response.stream::<Notification<Value>>(0)?;

        db.query(
            "CREATE person:young SET name = 'Young', age = 10, friend = person:friend;
             CREATE person:adult SET name = 'Adult', age = 30, friend = person:friend;",
        )
        .await?
        .check()?;
        let notification = next_notification(&mut stream).await?;
        assert_eq!(notification.action, Action::Create);
        assert_eq!(
            field(&notification.data, "name"),
            Some(&Value::from_t("Adult".to_owned()))
        );
        let friend = field(&notification.data, "friend").ok_or("no friend field")?;
        assert_eq!(
            field(friend, "name"),
            Some(&Value::from_t("Friend".to_owned())),
            "{friend:?}"
        );
        Ok(())
    });
}

#[test]
fn diff_and_value_live_queries_stream_through_the_sdk() {
    run(async {
        let db = with_person_table().await?;
        let mut diff = Live::diff().from("person").db(&db)?.await?;
        let mut diff = diff.stream::<Notification<Value>>(0)?;
        let mut value = Live::value(Expr::field("name"))
            .from("person")
            .db(&db)?
            .await?;
        let mut value = value.stream::<Notification<Value>>(0)?;

        db.query("CREATE person:tobie SET name = 'Tobie';")
            .await?
            .check()?;
        let patch = next_notification(&mut diff).await?;
        assert_eq!(patch.action, Action::Create);
        assert!(matches!(patch.data, Value::Array(_)), "{:?}", patch.data);
        let name = next_notification(&mut value).await?;
        assert_eq!(name.data, Value::from_t("Tobie".to_owned()));
        Ok(())
    });
}

#[test]
fn a_param_table_runs_when_it_holds_a_table() {
    run(async {
        let db = with_person_table().await?;
        let mut response = Batch::new()
            .statement(Let::new("t", Expr::function("type::table", ["person"])))
            .statement(Live::all().from(TableRef::param("t")))
            .db(&db)?
            .await?
            .check()?;
        let mut stream = response.stream::<Notification<Value>>(1)?;
        db.query("CREATE person:tobie;").await?.check()?;
        assert_eq!(next_notification(&mut stream).await?.action, Action::Create);
        Ok(())
    });
}

#[test]
fn a_param_table_holding_a_string_fails_at_run_time() {
    run(async {
        let db = with_person_table().await?;
        let query = Batch::new()
            .statement(Let::new("t", "person"))
            .statement(Live::all().from(TableRef::param("t")))
            .db(&db)?;
        let error = run_error(query.await).ok_or("a string table ran")?;
        assert!(
            error
                .to_string()
                .contains("Cannot execute LIVE statement using value"),
            "{error}"
        );
        Ok(())
    });
}

#[test]
fn live_on_a_missing_table_fails_at_run_time() {
    run(async {
        let db = fresh().await?;
        let query = Live::all().from("person").db(&db)?;
        let error = run_error(query.await).ok_or("a live query on a missing table ran")?;
        assert!(
            error
                .to_string()
                .contains("The table 'person' does not exist"),
            "{error}"
        );
        Ok(())
    });
}

#[test]
fn kill_of_an_unknown_id_fails_at_run_time() {
    run(async {
        let db = fresh().await?;
        let query = Kill::new(Uuid::new_v4()).db(&db)?;
        let error = run_error(query.await).ok_or("a kill of an unknown id ran")?;
        assert!(
            error
                .to_string()
                .contains("Cannot execute KILL statement using id"),
            "{error}"
        );
        Ok(())
    });
}

#[test]
fn live_and_kill_build_inside_a_batch_and_a_transaction() -> Result<(), QueryError> {
    let batch = Batch::new()
        .statement(Live::all().from("person"))
        .statement(Kill::param("id"))
        .build()?;
    assert_eq!(batch.sql(), "LIVE SELECT * FROM person; KILL $id;");
    let transaction = Transaction::begin()
        .statement(Live::diff().from("person"))
        .statement(Kill::param("id"))
        .commit()
        .build()?;
    assert_eq!(
        transaction.sql(),
        "BEGIN TRANSACTION; LIVE SELECT DIFF FROM person; KILL $id; COMMIT TRANSACTION;"
    );
    Ok(())
}

#[test]
fn wrong_names_fail_to_build() {
    assert!(matches!(
        Live::all().from("").build(),
        Err(QueryError::EmptyName { clause: "live", .. })
    ));
    assert!(matches!(
        Kill::param("").build(),
        Err(QueryError::EmptyName { clause: "kill", .. })
    ));
    assert!(matches!(
        Kill::param("qb_x").build(),
        Err(QueryError::ReservedPrefix { .. })
    ));
}
