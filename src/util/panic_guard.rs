use std::panic::{AssertUnwindSafe, catch_unwind};
thread_local! {
    /// Depth rather than a bool so nested guarded decoder operations remain safe.
    static EXPECTED_PANIC_DEPTH: std::cell::Cell<u32> = const { std::cell::Cell::new(0) };
}

/// Catch a known third-party panic without temporarily replacing the global
/// panic hook. The permanent terminal-safety hook consults this thread-local
/// guard and stays active for unrelated threads.
pub(crate) fn catch_expected_panic<F, R>(operation: F) -> std::thread::Result<R>
where
    F: FnOnce() -> R,
{
    EXPECTED_PANIC_DEPTH.with(|depth| depth.set(depth.get().saturating_add(1)));
    let result = catch_unwind(AssertUnwindSafe(operation));
    EXPECTED_PANIC_DEPTH.with(|depth| depth.set(depth.get().saturating_sub(1)));
    result
}

#[cfg(feature = "terminal-ui")]
pub(super) fn expected_panic_on_this_thread() -> bool {
    EXPECTED_PANIC_DEPTH.with(|depth| depth.get() > 0)
}
