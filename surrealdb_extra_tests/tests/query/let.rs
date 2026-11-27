use surrealdb::Surreal;
use surrealdb::engine::local::{Db, Mem};
use surrealdb::types::{Kind, RecordId, SurrealValue, Value};
use surrealdb_extra::query::{Create, Expr, Let, Query, QueryError, Raw, Select};

use crate::embedded_db::run;

type TestError = Box<dyn std::error::Error + Send + Sync>;

async fn fresh() -> Result<Surreal<Db>, surrealdb::Error> {
    let db = Surreal::new::<Mem>(()).await?;
    db.use_ns("t").use_db("t").await?;
    Ok(db)
}

/// Runs the `LET` and then `RETURN $name` in the same query, where the
/// variable lives, and gives back what it holds.
async fn value_after(db: &Surreal<Db>, query: Query, name: &str) -> Result<Value, TestError> {
    let (sql, variables) = query.into_parts();
    let mut response = db
        .query(format!("{sql}; RETURN ${name}"))
        .bind(variables)
        .await?
        .check()?;
    Ok(response.take(1)?)
}

#[test]
fn a_bound_value_renders_with_and_without_a_kind_and_runs() {
    run(async {
        let db = fresh().await?;
        let query = Let::new("limit", 5).build()?;
        assert_eq!(query.sql(), "LET $limit = $qb_0");
        assert_eq!(query.variables().len(), 1);
        assert_eq!(query.variables().get("qb_0"), Some(&5_i64.into_value()));
        assert_eq!(value_after(&db, query, "limit").await?, 5_i64.into_value());

        let query = Let::new("limit", 5).kind(Kind::Int).build()?;
        assert_eq!(query.sql(), "LET $limit: int = $qb_0");
        assert_eq!(value_after(&db, query, "limit").await?, 5_i64.into_value());
        Ok(())
    });
}

#[test]
fn none_and_null_render_as_keywords_and_fit_their_kinds() {
    run(async {
        let db = fresh().await?;
        let query = Let::new("x", Expr::none()).kind(Kind::None).build()?;
        assert_eq!(query.sql(), "LET $x: none = NONE");
        assert!(query.variables().is_empty());
        assert_eq!(value_after(&db, query, "x").await?, Value::None);

        let query = Let::new("y", Expr::null()).kind(Kind::Null).build()?;
        assert_eq!(query.sql(), "LET $y: null = NULL");
        assert_eq!(value_after(&db, query, "y").await?, Value::Null);
        Ok(())
    });
}

#[test]
fn a_create_value_numbers_on_and_creates_the_record() {
    run(async {
        let db = fresh().await?;
        let tobie = RecordId::new("person", "tobie");
        let query = Let::new("user", Create::new(tobie.clone()).set("name", "Tobie")).build()?;
        assert_eq!(query.sql(), "LET $user = (CREATE $qb_0 SET name = $qb_1)");
        assert_eq!(query.variables().len(), 2);
        assert_eq!(
            query.variables().get("qb_0"),
            Some(&tobie.clone().into_value())
        );
        assert_eq!(
            query.variables().get("qb_1"),
            Some(&"Tobie".to_string().into_value())
        );

        let (sql, variables) = query.into_parts();
        db.query(sql).bind(variables).await?.check()?;

        let query = Select::value(Expr::field("name"))
            .from_only(tobie)
            .build()?;
        let (sql, variables) = query.into_parts();
        let name: Value = db.query(sql).bind(variables).await?.check()?.take(0)?;
        assert_eq!(name, "Tobie".to_string().into_value());
        Ok(())
    });
}

#[test]
fn a_keyword_name_stays_bare_and_an_odd_name_is_backticked_and_both_run() {
    run(async {
        let db = fresh().await?;
        let query = Let::new("value", 1).build()?;
        assert_eq!(query.sql(), "LET $value = $qb_0");
        assert_eq!(value_after(&db, query, "value").await?, 1_i64.into_value());

        let query = Let::new("odd name", 2).build()?;
        assert_eq!(query.sql(), "LET $`odd name` = $qb_0");
        assert_eq!(
            value_after(&db, query, "`odd name`").await?,
            2_i64.into_value()
        );
        Ok(())
    });
}

#[test]
fn each_name_rule_fails_with_a_message_naming_the_variable() {
    let error = Let::new("", 1).build().unwrap_err();
    assert!(matches!(error, QueryError::EmptyName { .. }));
    assert_eq!(error.to_string(), "empty variable name in `let`");

    let error = Let::new("qb_x", 1).build().unwrap_err();
    assert!(matches!(error, QueryError::ReservedPrefix { .. }));
    assert_eq!(
        error.to_string(),
        "variable `qb_x` uses the reserved prefix `qb_`"
    );

    for name in ["access", "auth", "token", "session"] {
        let error = Let::new(name, 1).build().unwrap_err();
        assert!(matches!(error, QueryError::ProtectedVariable { .. }));
        assert_eq!(
            error.to_string(),
            format!("variable `{name}` is protected and can't be set with `LET`")
        );
    }

    let error = Let::new("x", Raw::new("$x + 1").bind("x", 1))
        .build()
        .unwrap_err();
    assert!(matches!(error, QueryError::LetShadowsBinding { .. }));
    assert_eq!(
        error.to_string(),
        "variable `x` is set by `LET` and also bound by a raw fragment"
    );
}

#[test]
fn the_database_refuses_the_protected_names_in_lower_case_only() {
    run(async {
        let db = fresh().await?;
        for name in ["access", "auth", "token", "session"] {
            let error = db
                .query(format!("LET ${name} = 1"))
                .await?
                .check()
                .unwrap_err();
            assert!(
                error.to_string().contains("is a protected variable"),
                "{name}: {error}"
            );
        }
        for name in ["Auth", "TOKEN", "sessions"] {
            let query = Let::new(name, 1).build()?;
            assert_eq!(value_after(&db, query, name).await?, 1_i64.into_value());
        }
        Ok(())
    });
}

#[test]
fn a_value_that_does_not_fit_its_kind_builds_and_the_database_refuses_it() {
    run(async {
        let db = fresh().await?;
        let query = Let::new("limit", "five").kind(Kind::Int).build()?;
        assert_eq!(query.sql(), "LET $limit: int = $qb_0");
        let (sql, variables) = query.into_parts();
        let error = db.query(sql).bind(variables).await?.check().unwrap_err();
        assert!(
            error.to_string().contains("couldn't coerce value"),
            "{error}"
        );
        Ok(())
    });
}

#[test]
fn let_is_clone_send_and_sync_and_its_debug_redacts_bound_values() {
    fn assert_send_sync<T: Send + Sync>() {}
    assert_send_sync::<Let>();

    let statement = Let::new("password", "hunter2").kind(Kind::String);
    let debug = format!("{:?}", statement.clone());
    assert!(debug.contains("password"), "{debug}");
    assert!(debug.contains("<redacted>"), "{debug}");
    assert!(!debug.contains("hunter2"), "{debug}");
    assert_eq!(
        statement.clone().build().unwrap(),
        statement.build().unwrap()
    );
}
