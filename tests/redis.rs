#![cfg(feature = "redis_store")]
#![allow(
    clippy::unused_async,
    clippy::unused_async_trait_impl,
    clippy::unwrap_used,
    clippy::unnecessary_wraps,
    clippy::arithmetic_side_effects
)]

use kash::{RedisCacheError, kash};
use thiserror::Error;

#[derive(Error, Debug, PartialEq, Clone)]
enum TestError {
    #[error("error with redis cache `{0}`")]
    RedisError(String),
    #[error("count `{0}`")]
    Count(u32),
}

impl From<RedisCacheError> for TestError {
    fn from(e: RedisCacheError) -> Self {
        TestError::RedisError(format!("{e:?}"))
    }
}

#[kash(
    redis(prefix_block = "{ \"__kash_redis_proc_macro_test_fn_kash_redis:\" }"),
    ttl = "1"
)]
fn kash_redis(n: u32) -> Result<u32, TestError> {
    if n < 5 {
        Ok(n)
    } else {
        Err(TestError::Count(n))
    }
}

mod same_name_a {
    use super::*;

    #[kash(redis)]
    pub fn same_name(n: u32) -> Result<u32, TestError> {
        Ok(n)
    }
}

mod same_name_b {
    use super::*;

    #[kash(redis)]
    pub fn same_name(n: u32) -> Result<u32, TestError> {
        Ok(n + 100)
    }
}

#[test]
fn same_named_functions_of_different_modules_have_their_own_cache() {
    use kash::IOKash;
    same_name_a::SAME_NAME.get().unwrap().clear().unwrap();
    same_name_b::SAME_NAME.get().unwrap().clear().unwrap();
    for _ in 0..2 {
        assert_eq!(same_name_a::same_name(1), Ok(1));
        assert_eq!(same_name_b::same_name(1), Ok(101));
    }
}

static WRONG_TYPE_CALLS: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

#[kash(redis(prefix_block = "{ \"__kash_redis_proc_macro_test_fn_wrong_type:\" }"))]
fn wrong_type(n: u32) -> Result<u32, TestError> {
    WRONG_TYPE_CALLS.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    Ok(n)
}

#[test]
fn a_value_the_store_fails_to_read_is_a_cache_miss() {
    use redis::Commands;
    let key = "kash:__kash_redis_proc_macro_test_fn_wrong_type:1";
    let client = redis::Client::open(std::env::var("KASH_REDIS_CONNECTION_STRING").unwrap());
    let mut conn = client.unwrap().get_connection().unwrap();
    let _: () = conn.del(key).unwrap();
    // a list, so reading it as a value fails with WRONGTYPE
    let _: () = conn.lpush(key, "not a value").unwrap();

    assert_eq!(wrong_type(1), Ok(1));
    // the failed read didn't stop the value from being cached
    assert_eq!(wrong_type(1), Ok(1));
    assert_eq!(
        WRONG_TYPE_CALLS.load(std::sync::atomic::Ordering::SeqCst),
        1
    );
}

#[test]
fn test_kash_redis() {
    assert_eq!(kash_redis(1), Ok(1));
    assert_eq!(kash_redis(1), Ok(1));
    assert_eq!(kash_redis(5), Err(TestError::Count(5)));
    assert_eq!(kash_redis(6), Err(TestError::Count(6)));
}

#[kash(redis)]
fn kash_redis_cache_create(n: u32) -> Result<u32, TestError> {
    if n < 5 {
        Ok(n)
    } else {
        Err(TestError::Count(n))
    }
}

#[test]
fn test_kash_redis_cache_create() {
    assert_eq!(kash_redis_cache_create(1), Ok(1));
    assert_eq!(kash_redis_cache_create(1), Ok(1));
    assert_eq!(kash_redis_cache_create(5), Err(TestError::Count(5)));
    assert_eq!(kash_redis_cache_create(6), Err(TestError::Count(6)));
}

#[cfg(feature = "redis_tokio")]
mod async_redis_tests {
    use super::*;

    #[kash(
        redis(prefix_block = "{ \"__kash_redis_proc_macro_test_fn_async_kash_redis:\" }"),
        ttl = "1"
    )]
    async fn async_kash_redis(n: u32) -> Result<u32, TestError> {
        if n < 5 {
            Ok(n)
        } else {
            Err(TestError::Count(n))
        }
    }

    #[tokio::test]
    async fn test_async_kash_redis() {
        assert_eq!(async_kash_redis(1).await, Ok(1));
        assert_eq!(async_kash_redis(1).await, Ok(1));
        assert_eq!(async_kash_redis(5).await, Err(TestError::Count(5)));
        assert_eq!(async_kash_redis(6).await, Err(TestError::Count(6)));
    }

    #[kash(redis, ttl = "1", name = "async_kash_redis_test_cache_create")]
    async fn async_kash_redis_cache_create(n: u32) -> Result<u32, TestError> {
        if n < 5 {
            Ok(n)
        } else {
            Err(TestError::Count(n))
        }
    }

    #[tokio::test]
    async fn test_async_kash_redis_cache_create() {
        assert_eq!(async_kash_redis_cache_create(1).await, Ok(1));
        assert_eq!(async_kash_redis_cache_create(1).await, Ok(1));
        assert_eq!(
            async_kash_redis_cache_create(5).await,
            Err(TestError::Count(5))
        );
        assert_eq!(
            async_kash_redis_cache_create(6).await,
            Err(TestError::Count(6))
        );
    }
}

// Each function counts how often its body runs, so a cache hit and a recompute can be
// told apart. Redis keys outlive the test run, so each test clears its cache first.
mod counted {
    use super::*;
    use kash::IOKash;
    use std::sync::atomic::{AtomicU32, Ordering::SeqCst};

    // `prefixed` + key `15` and `prefixed1` + key `5` must not share a redis key
    #[kash(redis, ttl = "60")]
    fn prefixed(n: u32) -> Result<String, TestError> {
        Ok(format!("prefixed {n}"))
    }

    #[kash(redis, ttl = "60")]
    fn prefixed1(n: u32) -> Result<String, TestError> {
        Ok(format!("prefixed1 {n}"))
    }

    #[test]
    fn default_prefixes_do_not_collide() {
        PREFIXED.get().unwrap().clear().unwrap();
        PREFIXED1.get().unwrap().clear().unwrap();
        assert_eq!(prefixed(15), Ok("prefixed 15".into()));
        assert_eq!(prefixed1(5), Ok("prefixed1 5".into()));
        assert_eq!(prefixed(15), Ok("prefixed 15".into()));

        PREFIXED.get().unwrap().clear().unwrap();
        assert_eq!(PREFIXED.get().unwrap().get(&15).unwrap(), None);
        assert_eq!(
            PREFIXED1.get().unwrap().get(&5).unwrap(),
            Some("prefixed1 5".into()),
            "clearing one cache keeps the other"
        );
    }

    static RESULT_CALLS: AtomicU32 = AtomicU32::new(0);
    #[kash(redis)]
    fn redis_result(n: u32) -> Result<u32, TestError> {
        RESULT_CALLS.fetch_add(1, SeqCst);
        if n < 5 {
            Ok(n)
        } else {
            Err(TestError::Count(n))
        }
    }

    #[test]
    fn caches_only_ok_and_prime_refreshes() {
        REDIS_RESULT.get().unwrap().clear().unwrap();
        assert_eq!(redis_result(1), Ok(1));
        assert_eq!(redis_result(1), Ok(1));
        assert_eq!(redis_result(7), Err(TestError::Count(7)));
        assert_eq!(redis_result(7), Err(TestError::Count(7)));
        assert_eq!(RESULT_CALLS.load(SeqCst), 3);
        assert_eq!(REDIS_RESULT.get().unwrap().get(&7).unwrap(), None);
        assert_eq!(redis_result_prime_cache(1), Ok(1));
        assert_eq!(RESULT_CALLS.load(SeqCst), 4);
    }

    static OPTION_CALLS: AtomicU32 = AtomicU32::new(0);
    #[kash(redis, option)]
    fn redis_option(n: u32) -> Result<Option<u32>, TestError> {
        OPTION_CALLS.fetch_add(1, SeqCst);
        Ok((n < 5).then_some(n))
    }

    #[test]
    fn option_caches_only_some() {
        REDIS_OPTION.get().unwrap().clear().unwrap();
        assert_eq!(redis_option(1), Ok(Some(1)));
        assert_eq!(redis_option(1), Ok(Some(1)));
        assert_eq!(redis_option(7), Ok(None));
        assert_eq!(redis_option(7), Ok(None));
        assert_eq!(OPTION_CALLS.load(SeqCst), 3);
    }

    struct Offset(u32);
    static METHOD_CALLS: AtomicU32 = AtomicU32::new(0);
    impl Offset {
        #[kash(
            redis,
            in_impl,
            key(ty = "String", expr = r#"format!("{}-{n}", self.0)"#)
        )]
        fn add(&self, n: u32) -> Result<u32, TestError> {
            METHOD_CALLS.fetch_add(1, SeqCst);
            Ok(self.0 + n)
        }
    }

    #[test]
    fn in_impl_method_with_self() {
        Offset::add_get_cache_ident()
            .get()
            .unwrap()
            .clear()
            .unwrap();
        assert_eq!(Offset(1).add(1), Ok(2));
        assert_eq!(Offset(1).add(1), Ok(2));
        assert_eq!(Offset(2).add(1), Ok(3));
        assert_eq!(METHOD_CALLS.load(SeqCst), 2);
        assert_eq!(Offset(2).add_prime_cache(1), Ok(3));
        assert_eq!(METHOD_CALLS.load(SeqCst), 3);
    }

    static NO_ARGS_CALLS: AtomicU32 = AtomicU32::new(0);
    #[kash(redis)]
    fn redis_no_args() -> Result<u32, TestError> {
        Ok(NO_ARGS_CALLS.fetch_add(1, SeqCst))
    }

    #[test]
    fn function_without_arguments() {
        REDIS_NO_ARGS.get().unwrap().clear().unwrap();
        assert_eq!(redis_no_args(), Ok(0));
        assert_eq!(redis_no_args(), Ok(0));
        assert_eq!(redis_no_args_prime_cache(), Ok(1));
        assert_eq!(redis_no_args(), Ok(1));
        assert_eq!(NO_ARGS_CALLS.load(SeqCst), 2);
    }

    static STR_CALLS: AtomicU32 = AtomicU32::new(0);
    #[kash(redis)]
    fn redis_str_len(s: &str) -> Result<usize, TestError> {
        STR_CALLS.fetch_add(1, SeqCst);
        Ok(s.len())
    }

    #[test]
    fn str_arguments() {
        REDIS_STR_LEN.get().unwrap().clear().unwrap();
        assert_eq!(redis_str_len("abc"), Ok(3));
        assert_eq!(redis_str_len(&String::from("abc")), Ok(3));
        assert_eq!(redis_str_len("de"), Ok(2));
        assert_eq!(STR_CALLS.load(SeqCst), 2);
        assert_eq!(
            REDIS_STR_LEN
                .get()
                .unwrap()
                .get(&"abc".to_string())
                .unwrap(),
            Some(3)
        );
    }

    static SHARED_CALLS: AtomicU32 = AtomicU32::new(0);
    impl Offset {
        #[kash(redis, in_impl)]
        fn add_shared(&self, n: u32) -> Result<u32, TestError> {
            SHARED_CALLS.fetch_add(1, SeqCst);
            Ok(self.0 + n)
        }
    }

    #[test]
    fn in_impl_default_key_ignores_self() {
        Offset::add_shared_get_cache_ident()
            .get()
            .unwrap()
            .clear()
            .unwrap();
        assert_eq!(Offset(1).add_shared(1), Ok(2));
        assert_eq!(
            Offset(2).add_shared(1),
            Ok(2),
            "the default key is the arguments only"
        );
        assert_eq!(SHARED_CALLS.load(SeqCst), 1);
    }

    #[cfg(feature = "redis_tokio")]
    mod async_fns {
        use super::*;
        use kash::IOKashAsync;

        static CALLS: AtomicU32 = AtomicU32::new(0);
        struct Offset(u32);
        impl Offset {
            #[kash(
                redis,
                in_impl,
                key(ty = "String", expr = r#"format!("{}-{n}", self.0)"#)
            )]
            async fn async_add(&self, n: u32) -> Result<u32, TestError> {
                CALLS.fetch_add(1, SeqCst);
                if n < 5 {
                    Ok(self.0 + n)
                } else {
                    Err(TestError::Count(n))
                }
            }
        }

        static NO_ARGS_CALLS: AtomicU32 = AtomicU32::new(0);
        #[kash(redis)]
        async fn async_redis_no_args() -> Result<u32, TestError> {
            Ok(NO_ARGS_CALLS.fetch_add(1, SeqCst))
        }

        #[tokio::test]
        async fn function_without_arguments() {
            // the first call creates the cache; start from an empty one
            async_redis_no_args().await.unwrap();
            let cache = ASYNC_REDIS_NO_ARGS.get().unwrap();
            cache.clear().await.unwrap();
            NO_ARGS_CALLS.store(10, SeqCst);

            assert_eq!(async_redis_no_args().await, Ok(10));
            assert_eq!(async_redis_no_args().await, Ok(10));
            assert_eq!(async_redis_no_args_prime_cache().await, Ok(11));
            assert_eq!(async_redis_no_args().await, Ok(11));
            assert_eq!(NO_ARGS_CALLS.load(SeqCst), 12);
        }

        #[tokio::test]
        async fn in_impl_method_with_self() {
            // the first call creates the cache; start from an empty one
            Offset(0).async_add(0).await.unwrap();
            let cache = Offset::async_add_get_cache_ident().get().unwrap();
            cache.clear().await.unwrap();
            CALLS.store(0, SeqCst);

            assert_eq!(Offset(1).async_add(1).await, Ok(2));
            assert_eq!(Offset(1).async_add(1).await, Ok(2));
            assert_eq!(Offset(2).async_add(1).await, Ok(3));
            assert_eq!(Offset(2).async_add(7).await, Err(TestError::Count(7)));
            assert_eq!(Offset(2).async_add(7).await, Err(TestError::Count(7)));
            assert_eq!(CALLS.load(SeqCst), 4);
            assert_eq!(Offset(1).async_add_prime_cache(1).await, Ok(2));
            assert_eq!(CALLS.load(SeqCst), 5);
            assert_eq!(cache.get(&"1-1".to_string()).await.unwrap(), Some(2));
        }

        static OPTION_CALLS: AtomicU32 = AtomicU32::new(0);
        #[kash(redis, option)]
        async fn async_redis_option(n: u32) -> Result<Option<u32>, TestError> {
            OPTION_CALLS.fetch_add(1, SeqCst);
            Ok((n < 5).then_some(n))
        }

        #[tokio::test]
        async fn option_caches_only_some() {
            async_redis_option(0).await.unwrap();
            ASYNC_REDIS_OPTION.get().unwrap().clear().await.unwrap();
            OPTION_CALLS.store(0, SeqCst);

            assert_eq!(async_redis_option(1).await, Ok(Some(1)));
            assert_eq!(async_redis_option(1).await, Ok(Some(1)));
            assert_eq!(async_redis_option(7).await, Ok(None));
            assert_eq!(async_redis_option(7).await, Ok(None));
            assert_eq!(OPTION_CALLS.load(SeqCst), 3);
        }
    }
}

/// A redis cache that can't be created doesn't fail the function: it runs uncached, and the next
/// call tries to create the cache again.
///
/// That needs a connection string that doesn't work, and a running test can't safely change the
/// environment, so each test runs its `child_` test again in a child process with an invalid
/// `KASH_REDIS_CONNECTION_STRING`.
mod uncreatable_cache {
    use super::TestError;
    use kash::kash;
    use kash::stores::RedisCacheBuildError;
    use std::process::Command;
    use std::sync::atomic::{AtomicU32, Ordering::SeqCst};

    /// Set in the child process, where the `child_` tests run
    const CHILD: &str = "KASH_TEST_INVALID_CONNECTION_STRING";

    /// Runs the test at `path` of this binary in a child process with an invalid connection string
    fn run_in_child(path: &str) {
        let output = Command::new(std::env::current_exe().unwrap())
            .args([path, "--exact"])
            .env(CHILD, "1")
            .env("KASH_REDIS_CONNECTION_STRING", "not a connection string")
            .output()
            .unwrap();
        let stdout = String::from_utf8_lossy(&output.stdout);
        assert!(
            output.status.success() && stdout.contains("1 passed"),
            "{stdout}\n{}",
            String::from_utf8_lossy(&output.stderr)
        );
    }

    fn in_child() -> bool {
        std::env::var_os(CHILD).is_some()
    }

    static INVALID_CALLS: AtomicU32 = AtomicU32::new(0);

    #[kash(redis)]
    fn invalid(n: u32) -> Result<u32, TestError> {
        INVALID_CALLS.fetch_add(1, SeqCst);
        Ok(n)
    }

    #[test]
    fn a_cache_that_cant_be_created_runs_the_function_uncached() {
        run_in_child(
            "uncreatable_cache::child_a_cache_that_cant_be_created_runs_the_function_uncached",
        );
    }

    #[test]
    fn child_a_cache_that_cant_be_created_runs_the_function_uncached() {
        if !in_child() {
            return;
        }
        assert_eq!(invalid(1), Ok(1));
        assert_eq!(invalid(1), Ok(1));
        assert_eq!(INVALID_CALLS.load(SeqCst), 2);
        assert!(matches!(
            INVALID.get(),
            Err(RedisCacheBuildError::Connection(_))
        ));
    }

    #[cfg(feature = "redis_tokio")]
    mod async_fns {
        use super::{TestError, in_child, run_in_child};
        use kash::kash;
        use std::sync::atomic::{AtomicU32, Ordering::SeqCst};

        static ASYNC_INVALID_CALLS: AtomicU32 = AtomicU32::new(0);

        #[kash(redis)]
        async fn async_invalid(n: u32) -> Result<u32, TestError> {
            ASYNC_INVALID_CALLS.fetch_add(1, SeqCst);
            Ok(n)
        }

        #[test]
        fn a_cache_that_cant_be_created_runs_the_function_uncached() {
            run_in_child(
                "uncreatable_cache::async_fns::child_a_cache_that_cant_be_created_runs_the_function_uncached",
            );
        }

        #[tokio::test]
        async fn child_a_cache_that_cant_be_created_runs_the_function_uncached() {
            if !in_child() {
                return;
            }
            assert_eq!(async_invalid(1).await, Ok(1));
            assert_eq!(async_invalid(1).await, Ok(1));
            assert_eq!(ASYNC_INVALID_CALLS.load(SeqCst), 2);
            assert!(ASYNC_INVALID.get().is_none());
        }
    }
}

/// redis' async connection spawns tokio tasks, which panics outside a tokio runtime: an async redis
/// cache used outside one doesn't fail the function, it runs uncached
#[cfg(feature = "redis_tokio")]
mod outside_tokio {
    use super::TestError;
    use kash::kash;
    use std::future::Future;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicU32, Ordering::SeqCst};
    use std::task::{Context, Poll, Wake, Waker};

    struct Unpark(std::thread::Thread);

    impl Wake for Unpark {
        fn wake(self: Arc<Self>) {
            self.0.unpark();
        }
    }

    /// Runs `future` on this thread, outside any tokio runtime
    fn block_on<F: Future>(future: F) -> F::Output {
        let mut future = std::pin::pin!(future);
        let waker = Waker::from(Arc::new(Unpark(std::thread::current())));
        let mut context = Context::from_waker(&waker);
        loop {
            if let Poll::Ready(output) = future.as_mut().poll(&mut context) {
                return output;
            }
            std::thread::park();
        }
    }

    static NEVER_IN_TOKIO_CALLS: AtomicU32 = AtomicU32::new(0);

    #[kash(redis)]
    async fn never_in_tokio(n: u32) -> Result<u32, TestError> {
        NEVER_IN_TOKIO_CALLS.fetch_add(1, SeqCst);
        Ok(n)
    }

    #[test]
    fn a_cache_created_outside_tokio_runs_the_function_uncached() {
        assert_eq!(block_on(never_in_tokio(1)), Ok(1));
        assert_eq!(block_on(never_in_tokio(1)), Ok(1));
        assert_eq!(NEVER_IN_TOKIO_CALLS.load(SeqCst), 2);
        assert!(NEVER_IN_TOKIO.get().is_none());
    }

    static ONCE_IN_TOKIO_CALLS: AtomicU32 = AtomicU32::new(0);

    #[kash(redis)]
    async fn once_in_tokio(n: u32) -> Result<u32, TestError> {
        ONCE_IN_TOKIO_CALLS.fetch_add(1, SeqCst);
        Ok(n)
    }

    #[test]
    fn a_cache_used_outside_tokio_runs_the_function_uncached() {
        let runtime = tokio::runtime::Runtime::new().unwrap();
        assert_eq!(runtime.block_on(once_in_tokio(1)), Ok(1));
        drop(runtime);

        let calls = ONCE_IN_TOKIO_CALLS.load(SeqCst);
        assert_eq!(block_on(once_in_tokio(2)), Ok(2));
        assert_eq!(block_on(once_in_tokio(2)), Ok(2));
        assert_eq!(ONCE_IN_TOKIO_CALLS.load(SeqCst) - calls, 2);
    }
}
