use std::time::{Duration, Instant};

use surrealdb_extra::query::{Expr, If, Query, Sleep};

use crate::embedded_db::{TestResult, fresh, run};

/// Runs `query` on a fresh database and fails if any statement fails.
async fn runs(query: Query) -> TestResult {
    let db = fresh().await?;
    let (sql, variables) = query.into_parts();
    db.query(sql).bind(variables).await?.check()?;
    Ok(())
}

#[test]
fn a_500_millisecond_sleep_renders_its_duration_as_text_and_runs() {
    run(async {
        let query = Sleep::new(Duration::from_millis(500)).build()?;
        assert_eq!(query.sql(), "SLEEP 500ms");
        assert!(query.variables().is_empty());
        let started = Instant::now();
        runs(query).await?;
        assert!(started.elapsed() >= Duration::from_millis(500));
        Ok(())
    });
}

#[test]
fn a_duration_with_several_units_renders_each_unit_and_runs() {
    run(async {
        let query = Sleep::new(Duration::from_millis(1500)).build()?;
        assert_eq!(query.sql(), "SLEEP 1s500ms");
        runs(query).await
    });
}

#[test]
fn a_zero_sleep_renders_zero_nanoseconds_and_runs() {
    run(async {
        let query = Sleep::new(Duration::ZERO).build()?;
        assert_eq!(query.sql(), "SLEEP 0ns");
        runs(query).await
    });
}

#[test]
fn a_sleep_runs_inside_an_if_branch() {
    run(async {
        let query = If::when(Expr::value(1_i64).lt(2_i64))
            .then(Sleep::new(Duration::from_millis(10)))
            .build()?;
        assert!(query.sql().contains("SLEEP 10ms"), "{}", query.sql());
        let started = Instant::now();
        runs(query).await?;
        assert!(started.elapsed() >= Duration::from_millis(10));
        Ok(())
    });
}
