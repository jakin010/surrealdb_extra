use surrealdb::Surreal;
use surrealdb::engine::local::{Db, Mem};
use surrealdb::types::{RecordId, SurrealValue, Value};
use surrealdb_extra::query::Query;

pub(crate) type TestError = Box<dyn std::error::Error + Send + Sync>;
pub(crate) type TestResult = Result<(), TestError>;

const STACK_SIZE: usize = 32 * 1024 * 1024;

/// The embedded engine needs more stack than the default 2 MB test thread in debug builds.
pub(crate) fn run(fut: impl std::future::Future<Output = TestResult> + Send + 'static) {
    let thread = std::thread::Builder::new()
        .stack_size(STACK_SIZE)
        .spawn(|| -> TestResult {
            tokio::runtime::Builder::new_multi_thread()
                .enable_all()
                .thread_stack_size(STACK_SIZE)
                .build()?
                .block_on(fut)
        });
    let joined = match thread {
        Ok(handle) => handle.join(),
        Err(e) => panic!("cannot spawn the test thread: {e}"),
    };
    match joined {
        Ok(Ok(())) => {}
        Ok(Err(e)) => panic!("{e}"),
        Err(panic) => std::panic::resume_unwind(panic),
    }
}

/// A new in-memory database with a namespace and database selected.
pub(crate) async fn fresh() -> Result<Surreal<Db>, surrealdb::Error> {
    let db = Surreal::new::<Mem>(()).await?;
    db.use_ns("test").use_db("test").await?;
    Ok(db)
}

/// Sends the query with its variables and gives back the first result.
pub(crate) async fn fetch<T: SurrealValue>(db: &Surreal<Db>, query: Query) -> Result<T, TestError> {
    fetch_with(db, query, Vec::new()).await
}

/// Sends the query with its variables and these extra parameters, and gives
/// back the first result.
pub(crate) async fn fetch_with<T: SurrealValue>(
    db: &Surreal<Db>, query: Query, parameters: Vec<(&'static str, Value)>,
) -> Result<T, TestError> {
    let (sql, variables) = query.into_parts();
    let mut request = db.query(sql).bind(variables);
    for parameter in parameters {
        request = request.bind(parameter);
    }
    let value: Value = request.await?.check()?.take(0)?;
    Ok(T::from_value(value)?)
}

/// Sends the query with its variables and gives back every statement's
/// result, in order.
pub(crate) async fn results(db: &Surreal<Db>, query: Query) -> Result<Vec<Value>, TestError> {
    let (sql, variables) = query.into_parts();
    let mut response = db.query(sql).bind(variables).await?.check()?;
    let mut values = Vec::new();
    for index in 0..response.num_statements() {
        values.push(response.take::<Value>(index)?);
    }
    Ok(values)
}

/// The record's fields without its `id`.
pub(crate) async fn record(db: &Surreal<Db>, id: RecordId) -> Result<Value, TestError> {
    let value: Value = db
        .query("SELECT * OMIT id FROM ONLY $record")
        .bind(("record", id))
        .await?
        .check()?
        .take(0)?;
    Ok(value)
}

/// How many records the table holds.
pub(crate) async fn count(db: &Surreal<Db>, table: &str) -> Result<i64, TestError> {
    let value: Value = db
        .query("count(SELECT * FROM type::table($table))")
        .bind(("table", table.to_string()))
        .await?
        .check()?
        .take(0)?;
    Ok(i64::from_value(value)?)
}

/// Runs the SurrealQL text and gives back the first result.
pub(crate) async fn select_value<T: SurrealValue>(
    db: &Surreal<Db>, sql: &str,
) -> Result<T, TestError> {
    let value: Value = db.query(sql).await?.check()?.take(0)?;
    Ok(T::from_value(value)?)
}

/// Checks that the query binds exactly `$qb_0..` with these values, in order.
pub(crate) fn assert_variables(query: &Query, expected: &[Value]) {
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

/// The `id` of each returned record; a value that isn't a record stays as it is.
pub(crate) fn ids_of(rows: Vec<Value>) -> Vec<Value> {
    rows.into_iter()
        .map(|row| match row {
            Value::Object(object) => object.get("id").cloned().unwrap_or(Value::None),
            other => other,
        })
        .collect()
}
