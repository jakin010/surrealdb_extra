use surrealdb::Surreal;
use surrealdb::engine::local::{Db, Mem};
use surrealdb::types::{RecordId, SurrealValue, object};
use surrealdb_extra::query::{Expr, Query, Select, Throw};

use crate::embedded_db::run;

async fn database() -> Result<Surreal<Db>, surrealdb::Error> {
    let db = Surreal::new::<Mem>(()).await?;
    db.use_ns("test").use_db("test").await?;
    Ok(db)
}

/// The error the database returns for the query, or `None` if it succeeds.
async fn error_of(
    db: &Surreal<Db>, query: Query,
) -> Result<Option<String>, Box<dyn std::error::Error + Send + Sync>> {
    let (sql, variables) = query.into_parts();
    let response = db.query(sql).bind(variables).await?;
    Ok(response.check().err().map(|error| error.to_string()))
}

#[derive(Debug, Clone, SurrealValue)]
struct Failure {
    code: i64,
    reason: String,
}

#[test]
fn throwing_a_string_renders_one_variable_and_the_database_returns_it() {
    run(async {
        let query = Throw::new("insufficient funds").build()?;
        assert_eq!(query.sql(), "THROW $qb_0");
        assert_eq!(query.variables().len(), 1);
        assert_eq!(
            query.variables().get("qb_0"),
            Some(&"insufficient funds".into_value())
        );
        let error = error_of(&database().await?, query)
            .await?
            .ok_or("THROW succeeded")?;
        assert!(
            error.contains("An error occurred: insufficient funds"),
            "{error}"
        );
        Ok(())
    });
}

#[test]
fn throwing_a_parameter_renders_its_name_and_throws_its_value() {
    run(async {
        let query = Throw::new(Expr::param("error")).build()?;
        assert_eq!(query.sql(), "THROW $error");
        assert!(query.variables().is_empty());
        let db = database().await?;
        let (sql, _) = query.into_parts();
        let response = db.query(sql).bind(("error", "from a parameter")).await?;
        let error = response.check().err().ok_or("THROW succeeded")?.to_string();
        assert!(
            error.contains("An error occurred: from a parameter"),
            "{error}"
        );
        Ok(())
    });
}

#[test]
fn throwing_an_object_returns_an_error_holding_its_fields() {
    run(async {
        let query = Throw::new(object! { code: 42_i64 }).build()?;
        assert_eq!(query.sql(), "THROW $qb_0");
        let error = error_of(&database().await?, query)
            .await?
            .ok_or("THROW succeeded")?;
        assert!(error.starts_with("An error occurred:"), "{error}");
        assert!(error.contains("code"), "{error}");
        assert!(error.contains("42"), "{error}");
        Ok(())
    });
}

#[test]
fn throwing_a_derived_struct_returns_an_error_holding_its_fields() {
    run(async {
        let failure = Failure {
            code: 7,
            reason: "card declined".to_string(),
        };
        let query = Throw::new(failure.clone()).build()?;
        assert_eq!(query.sql(), "THROW $qb_0");
        assert_eq!(query.variables().get("qb_0"), Some(&failure.into_value()));
        let error = error_of(&database().await?, query)
            .await?
            .ok_or("THROW succeeded")?;
        assert!(error.starts_with("An error occurred:"), "{error}");
        assert!(error.contains("code"), "{error}");
        assert!(error.contains('7'), "{error}");
        assert!(error.contains("card declined"), "{error}");
        Ok(())
    });
}

#[test]
fn throwing_a_subquery_throws_what_it_returns() {
    run(async {
        let db = database().await?;
        db.query("CREATE reason:1 SET text = 'from a subquery'")
            .await?
            .check()?;
        let query =
            Throw::new(Select::value(Expr::field("text")).from_only(RecordId::new("reason", 1)))
                .build()?;
        assert_eq!(query.sql(), "THROW (SELECT VALUE text FROM ONLY $qb_0)");
        let error = error_of(&db, query).await?.ok_or("THROW succeeded")?;
        assert!(
            error.contains("An error occurred: from a subquery"),
            "{error}"
        );
        Ok(())
    });
}

#[test]
fn a_throw_built_from_a_clone_fails_the_same_way() {
    run(async {
        let throw = Throw::new("again");
        let first = error_of(&database().await?, throw.clone().build()?).await?;
        let second = error_of(&database().await?, throw.build()?).await?;
        assert_eq!(first, second);
        assert!(first.is_some_and(|error| error.contains("again")));
        Ok(())
    });
}
