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
        PREFIXED.clear().unwrap();
        PREFIXED1.clear().unwrap();
        assert_eq!(prefixed(15), Ok("prefixed 15".into()));
        assert_eq!(prefixed1(5), Ok("prefixed1 5".into()));
        assert_eq!(prefixed(15), Ok("prefixed 15".into()));

        PREFIXED.clear().unwrap();
        assert_eq!(PREFIXED.get(&15).unwrap(), None);
        assert_eq!(
            PREFIXED1.get(&5).unwrap(),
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
        REDIS_RESULT.clear().unwrap();
        assert_eq!(redis_result(1), Ok(1));
        assert_eq!(redis_result(1), Ok(1));
        assert_eq!(redis_result(7), Err(TestError::Count(7)));
        assert_eq!(redis_result(7), Err(TestError::Count(7)));
        assert_eq!(RESULT_CALLS.load(SeqCst), 3);
        assert_eq!(REDIS_RESULT.get(&7).unwrap(), None);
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
        REDIS_OPTION.clear().unwrap();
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
        Offset::add_get_cache_ident().clear().unwrap();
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
        REDIS_NO_ARGS.clear().unwrap();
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
        REDIS_STR_LEN.clear().unwrap();
        assert_eq!(redis_str_len("abc"), Ok(3));
        assert_eq!(redis_str_len(&String::from("abc")), Ok(3));
        assert_eq!(redis_str_len("de"), Ok(2));
        assert_eq!(STR_CALLS.load(SeqCst), 2);
        assert_eq!(REDIS_STR_LEN.get(&"abc".to_string()).unwrap(), Some(3));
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
        Offset::add_shared_get_cache_ident().clear().unwrap();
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
