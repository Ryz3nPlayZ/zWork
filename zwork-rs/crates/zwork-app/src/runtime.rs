//! Shared tokio runtime for backend supervision, HTTP and SSE.
//!
//! GPUI's foreground executor is single-threaded and not a tokio reactor;
//! reqwest/tokio work runs here and reports back over `async_channel`.

use std::sync::OnceLock;

static RUNTIME: OnceLock<tokio::runtime::Runtime> = OnceLock::new();

pub fn runtime() -> &'static tokio::runtime::Runtime {
    RUNTIME.get_or_init(|| {
        tokio::runtime::Builder::new_multi_thread()
            .worker_threads(3)
            .thread_name("zwork-net")
            .enable_all()
            .build()
            .expect("failed to start tokio runtime")
    })
}
