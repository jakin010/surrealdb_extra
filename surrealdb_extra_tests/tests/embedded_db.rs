pub(crate) type TestResult = Result<(), Box<dyn std::error::Error + Send + Sync>>;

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
