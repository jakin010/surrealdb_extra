use surrealdb::Surreal;
use surrealdb::engine::local::{Db, Mem};
use surrealdb::types::{SurrealValue, Value};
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
    let (sql, variables) = query.into_parts();
    let value: Value = db.query(sql).bind(variables).await?.check()?.take(0)?;
    Ok(T::from_value(value)?)
}

/// Runs the SurrealQL text and gives back the first result.
pub(crate) async fn select_value<T: SurrealValue>(
    db: &Surreal<Db>, sql: &str,
) -> Result<T, TestError> {
    let value: Value = db.query(sql).await?.check()?.take(0)?;
    Ok(T::from_value(value)?)
}
