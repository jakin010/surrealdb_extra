use std::time::Duration;

use surrealdb::Surreal;
use surrealdb::engine::local::Db;
use surrealdb::types::{Object, RecordId, SurrealValue, Value, object};
use surrealdb_extra::query::{
    Assign, Batch, Content, Create, Expr, Field, Let, NoData, Query, QueryError, Returning,
    Selection,
};

use crate::embedded_db::{fresh, run};

async fn execute(db: &Surreal<Db>, query: Query) -> Result<Value, surrealdb::Error> {
    let (sql, variables) = query.into_parts();
    let mut response = db.query(sql).bind(variables).await?.check()?;
    response.take(0)
}

#[derive(Debug, PartialEq, SurrealValue)]
struct Person {
    name: String,
    age: i64,
}

#[test]
fn the_section_six_example_renders_exactly_and_creates_the_record() {
    let query = Create::new(RecordId::new("person", "tobie"))
        .only()
        .set("name", "Tobie")
        .set_add("tags", "new")
        .set_add_unique("seen", "home")
        .set_subtract("score", 1)
        .returning(Returning::After)
        .timeout(Duration::from_secs(2))
        .build()
        .unwrap();
    assert_eq!(
        query.sql(),
        "CREATE ONLY $qb_0 SET name = $qb_1, tags += $qb_2, seen +?= $qb_3, \
         score -= $qb_4 RETURN AFTER TIMEOUT 2s"
    );
    let variables = query.variables();
    assert_eq!(variables.len(), 5);
    assert_eq!(
        variables.get("qb_0"),
        Some(&RecordId::new("person", "tobie").into_value())
    );
    assert_eq!(variables.get("qb_1"), Some(&"Tobie".into_value()));
    assert_eq!(variables.get("qb_2"), Some(&"new".into_value()));
    assert_eq!(variables.get("qb_3"), Some(&"home".into_value()));
    assert_eq!(variables.get("qb_4"), Some(&1_i64.into_value()));

    run(async move {
        let db = fresh().await?;
        let created = execute(&db, query).await?;
        let Value::Object(record) = created else {
            return Err(format!("CREATE ONLY returned {created:?}, not one record").into());
        };
        assert_eq!(
            record.get("id"),
            Some(&RecordId::new("person", "tobie").into_value())
        );
        assert_eq!(record.get("name"), Some(&"Tobie".into_value()));
        assert_eq!(record.get("tags"), Some(&vec!["new"].into_value()));
        assert_eq!(record.get("seen"), Some(&vec!["home"].into_value()));
        assert_eq!(record.get("score"), Some(&(-1_i64).into_value()));
        Ok(())
    });
}

#[test]
fn content_with_a_derived_struct_creates_the_record_with_that_content() {
    let query = Create::new(RecordId::new("person", "jaime"))
        .content(Person {
            name: "Jaime".to_string(),
            age: 30,
        })
        .build()
        .unwrap();
    assert_eq!(query.sql(), "CREATE $qb_0 CONTENT $qb_1");

    run(async move {
        let db = fresh().await?;
        execute(&db, query).await?;
        let stored: Option<Person> = db
            .query("SELECT name, age FROM ONLY person:jaime")
            .await?
            .take(0)?;
        assert_eq!(
            stored,
            Some(Person {
                name: "Jaime".to_string(),
                age: 30,
            })
        );
        Ok(())
    });
}

#[test]
fn content_with_an_object_creates_the_record_with_that_content() {
    let mut document = Object::new();
    document.insert("name", "Object");
    document.insert("age", 7_i64);
    let query = Create::new("person")
        .only()
        .content(document)
        .build()
        .unwrap();
    assert_eq!(query.sql(), "CREATE ONLY person CONTENT $qb_0");

    run(async move {
        let db = fresh().await?;
        let created = execute(&db, query).await?;
        let Value::Object(record) = created else {
            return Err(format!("CREATE ONLY returned {created:?}").into());
        };
        assert_eq!(record.get("name"), Some(&"Object".into_value()));
        assert_eq!(record.get("age"), Some(&7_i64.into_value()));
        Ok(())
    });
}

#[test]
fn every_return_form_renders_and_runs() {
    let cases = [
        (Returning::None, "RETURN NONE"),
        (Returning::Null, "RETURN NULL"),
        (Returning::Diff, "RETURN DIFF"),
        (Returning::After, "RETURN AFTER"),
        (Returning::Before, "RETURN BEFORE"),
        (Returning::value(Expr::field("name")), "RETURN VALUE name"),
        (
            Returning::fields([
                Selection::field("name"),
                Selection::field("age").alias("years"),
            ]),
            "RETURN name, age AS years",
        ),
    ];
    let mut queries = Vec::new();
    for (key, (returning, expected)) in cases.into_iter().enumerate() {
        let query = Create::new(RecordId::new("person", key as i64))
            .set("name", "Tobie")
            .set("age", 3_i64)
            .returning(returning)
            .build()
            .unwrap();
        assert_eq!(
            query.sql(),
            format!("CREATE $qb_0 SET name = $qb_1, age = $qb_2 {expected}")
        );
        queries.push(query);
    }

    run(async move {
        let db = fresh().await?;
        let mut results = Vec::new();
        for query in queries {
            results.push(execute(&db, query).await?);
        }
        let none = Value::Array(Vec::<Value>::new().into());
        assert_eq!(results[0], none, "RETURN NONE");
        assert_eq!(results[3].clone().into_array()?.len(), 1, "RETURN AFTER");
        assert_eq!(results[5], vec!["Tobie"].into_value(), "RETURN VALUE name");
        let mut selected = Object::new();
        selected.insert("name", "Tobie");
        selected.insert("years", 3_i64);
        assert_eq!(results[6], vec![selected].into_value(), "RETURN fields");
        let count: Option<i64> = db
            .query("RETURN count(SELECT * FROM person)")
            .await?
            .take(0)?;
        assert_eq!(count, Some(7));
        Ok(())
    });
}

#[test]
fn repeated_targets_append_and_each_target_gets_a_record() {
    let query = Create::new(["a", "b"]).set("n", 1_i64).build().unwrap();
    assert_eq!(query.sql(), "CREATE a, b SET n = $qb_0");

    run(async move {
        let db = fresh().await?;
        let created = execute(&db, query).await?.into_array()?;
        assert_eq!(created.len(), 2);
        let tables: Vec<i64> = db
            .query("RETURN [count(SELECT * FROM a), count(SELECT * FROM b)]")
            .await?
            .take(0)?;
        assert_eq!(tables, vec![1, 1]);
        Ok(())
    });
}

#[test]
fn a_create_without_data_builds_and_runs() {
    let query = Create::new("person").build().unwrap();
    assert_eq!(query.sql(), "CREATE person");
    assert!(query.variables().is_empty());

    run(async move {
        let db = fresh().await?;
        let created = execute(&db, query).await?.into_array()?;
        assert_eq!(created.len(), 1);
        Ok(())
    });
}

#[test]
fn an_empty_target_list_fails_the_build_naming_create() {
    let error = Create::new(Vec::<RecordId>::new()).build().unwrap_err();
    assert!(
        matches!(
            error,
            QueryError::EmptyList {
                clause: "create",
                ..
            }
        ),
        "{error:?}"
    );
    assert_eq!(
        error.to_string(),
        "empty list in `create`, which needs at least one item"
    );
}

#[test]
fn set_to_none_renders_the_keyword_and_leaves_the_field_out() {
    let query = Create::new(RecordId::new("person", "none"))
        .only()
        .set("name", "Tobie")
        .set("nickname", Expr::none())
        .build()
        .unwrap();
    assert_eq!(
        query.sql(),
        "CREATE ONLY $qb_0 SET name = $qb_1, nickname = NONE"
    );

    run(async move {
        let db = fresh().await?;
        let created = execute(&db, query).await?;
        let Value::Object(record) = created else {
            return Err(format!("CREATE ONLY returned {created:?}").into());
        };
        assert_eq!(record.get("nickname"), None);
        Ok(())
    });
}

#[test]
fn create_only_with_two_targets_builds_and_fails_at_run_time() {
    let query = Create::new([RecordId::new("person", 1), RecordId::new("person", 2)])
        .only()
        .build()
        .unwrap();
    assert_eq!(query.sql(), "CREATE ONLY $qb_0, $qb_1");

    run(async move {
        let db = fresh().await?;
        let result = execute(&db, query).await;
        assert!(
            result.is_err(),
            "CREATE ONLY with two targets ran: {result:?}"
        );
        Ok(())
    });
}

#[test]
fn a_create_used_as_a_value_numbers_on_from_the_outer_query_and_runs() {
    let nested = Create::new(RecordId::new("person", "inner"))
        .only()
        .set("name", "Inner")
        .returning(Returning::value(Expr::field("id")));
    let query = Create::new(RecordId::new("log", 1))
        .only()
        .set("first", "outer")
        .set("made", nested)
        .build()
        .unwrap();
    assert_eq!(
        query.sql(),
        "CREATE ONLY $qb_0 SET first = $qb_1, made = \
         (CREATE ONLY $qb_2 SET name = $qb_3 RETURN VALUE id)"
    );
    assert_eq!(query.variables().len(), 4);

    run(async move {
        let db = fresh().await?;
        let created = execute(&db, query).await?;
        let Value::Object(record) = created else {
            return Err(format!("CREATE ONLY returned {created:?}").into());
        };
        assert_eq!(
            record.get("made"),
            Some(&RecordId::new("person", "inner").into_value())
        );
        let name: Option<String> = db
            .query("SELECT VALUE name FROM ONLY person:inner")
            .await?
            .take(0)?;
        assert_eq!(name.as_deref(), Some("Inner"));
        Ok(())
    });
}

#[test]
fn a_cloned_create_builds_equal_output_and_debug_redacts_values() {
    let create = Create::new(RecordId::new("person", "secret-key"))
        .set("password", "hunter2")
        .set_add("tags", Expr::value("tag-secret"));
    let first = create.clone().build().unwrap();
    let second = create.clone().build().unwrap();
    assert_eq!(first, second);

    let printed = format!("{create:?}");
    assert!(printed.contains("<redacted>"), "{printed}");
    for secret in ["secret-key", "hunter2", "tag-secret"] {
        assert!(!printed.contains(secret), "{printed}");
    }

    let content = Create::new("person").content(Person {
        name: "Hidden".to_string(),
        age: 99,
    });
    let printed = format!("{content:#?}");
    assert!(printed.contains("<redacted>"), "{printed}");
    assert!(!printed.contains("Hidden"), "{printed}");
}

#[test]
fn every_create_state_is_send_and_sync() {
    fn assert_send_sync<T: Send + Sync>() {}
    assert_send_sync::<Create<NoData>>();
    assert_send_sync::<Create<Assign>>();
    assert_send_sync::<Create<Content>>();
}

#[test]
fn content_with_a_parameter_creates_the_record_from_it() {
    run(async {
        let db = fresh().await?;
        let query = Batch::new()
            .statement(Let::new("doc", object! { name: "Param" }))
            .statement(Create::new(RecordId::new("person", "c")).content(Expr::param("doc")))
            .build()?;
        assert_eq!(query.sql(), "LET $doc = $qb_0; CREATE $qb_1 CONTENT $doc;");
        let (sql, variables) = query.into_parts();
        let mut response = db.query(sql).bind(variables).await?.check()?;
        let created: Value = response.take(1)?;
        assert_eq!(
            created,
            vec![object! { id: RecordId::new("person", "c"), name: "Param" }].into_value()
        );
        Ok(())
    });
}

#[test]
fn content_with_an_object_expression_computes_the_record() {
    let query = Create::new("person")
        .only()
        .content(Expr::object([
            ("n", Expr::value(2) * 3),
            ("name", Expr::value("e")),
        ]))
        .returning(Returning::value(Expr::field("n")))
        .build()
        .unwrap();
    assert_eq!(
        query.sql(),
        "CREATE ONLY person CONTENT { n: $qb_0 * $qb_1, name: $qb_2 } RETURN VALUE n"
    );
    run(async move {
        let db = fresh().await?;
        assert_eq!(execute(&db, query).await?, 6_i64.into_value());
        Ok(())
    });
}

#[test]
fn content_with_an_empty_object_creates_an_empty_record() {
    let query = Create::new(RecordId::new("person", "d"))
        .content(Expr::object(Vec::<(&str, Expr)>::new()))
        .build()
        .unwrap();
    assert_eq!(query.sql(), "CREATE $qb_0 CONTENT {}");
    run(async move {
        let db = fresh().await?;
        assert_eq!(
            execute(&db, query).await?,
            vec![object! { id: RecordId::new("person", "d") }].into_value()
        );
        Ok(())
    });
}

#[test]
fn content_with_a_field_fails_when_it_runs_because_the_record_has_no_fields_yet() {
    let query = Create::new("person")
        .content(Field::new("sub"))
        .build()
        .unwrap();
    assert_eq!(query.sql(), "CREATE person CONTENT sub");
    run(async move {
        let db = fresh().await?;
        let error = execute(&db, query).await.unwrap_err();
        assert!(
            error
                .to_string()
                .contains("Cannot use NONE in a CONTENT clause"),
            "{error}"
        );
        Ok(())
    });
}
