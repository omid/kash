#![cfg(feature = "disk_store")]
#![allow(
    clippy::unused_async,
    clippy::unused_async_trait_impl,
    clippy::unwrap_used,
    clippy::unnecessary_wraps,
    clippy::arithmetic_side_effects
)]

use kash::{DiskCacheError, kash};
use thiserror::Error;

#[derive(Error, Debug, PartialEq, Clone)]
enum TestError {
    #[error("error with disk cache `{0}`")]
    DiskError(String),
    #[error("count `{0}`")]
    Count(u32),
}

impl From<DiskCacheError> for TestError {
    fn from(e: DiskCacheError) -> Self {
        TestError::DiskError(format!("{e:?}"))
    }
}

#[kash(disk, ttl = "1")]
fn kash_disk(n: u32) -> Result<u32, TestError> {
    if n < 5 {
        Ok(n)
    } else {
        Err(TestError::Count(n))
    }
}

#[test]
fn test_kash_disk() {
    assert_eq!(kash_disk(1), Ok(1));
    assert_eq!(kash_disk(1), Ok(1));
    assert_eq!(kash_disk(5), Err(TestError::Count(5)));
    assert_eq!(kash_disk(6), Err(TestError::Count(6)));
}

#[kash(ttl = "1", disk)]
fn kash_disk_cache_create(n: u32) -> Result<u32, TestError> {
    if n < 5 {
        Ok(n)
    } else {
        Err(TestError::Count(n))
    }
}

#[test]
fn test_kash_disk_cache_create() {
    assert_eq!(kash_disk_cache_create(1), Ok(1));
    assert_eq!(kash_disk_cache_create(1), Ok(1));
    assert_eq!(kash_disk_cache_create(5), Err(TestError::Count(5)));
    assert_eq!(kash_disk_cache_create(6), Err(TestError::Count(6)));
}

/// Just calling the macro with `connection_config` to test, it doesn't break with an expected string
/// for `connection_config`.
/// There are no simple tests to test this here
#[kash(disk(
    connection_config = r#"{ let mut config = redb::Builder::new(); config.set_cache_size(1 << 20); config }"#
))]
fn kash_disk_connection_config(n: u32) -> Result<u32, TestError> {
    if n < 5 {
        Ok(n)
    } else {
        Err(TestError::Count(n))
    }
}

/// Just calling the macro with `sync_to_disk_on_cache_change` to test it doesn't break with an expected value
/// There are no simple tests to test this here
#[kash(disk(sync_to_disk_on_cache_change))]
fn kash_disk_sync_to_disk_on_cache_change(n: u32) -> Result<u32, TestError> {
    if n < 5 {
        Ok(n)
    } else {
        Err(TestError::Count(n))
    }
}

/// Just calling the macro with `flush_every_ms` to test it doesn't break with an expected value
#[kash(disk(flush_every_ms = "Some(1000)"))]
fn kash_disk_flush_every_ms(n: u32) -> Result<u32, TestError> {
    if n < 5 {
        Ok(n)
    } else {
        Err(TestError::Count(n))
    }
}

#[test]
fn disk_cache_options_build_a_working_cache() {
    for _ in 0..2 {
        assert_eq!(kash_disk_connection_config(1), Ok(1));
        assert_eq!(kash_disk_connection_config(5), Err(TestError::Count(5)));
        assert_eq!(kash_disk_flush_every_ms(1), Ok(1));
        assert_eq!(kash_disk_flush_every_ms(5), Err(TestError::Count(5)));
        assert_eq!(kash_disk_sync_to_disk_on_cache_change(1), Ok(1));
        assert_eq!(
            kash_disk_sync_to_disk_on_cache_change(5),
            Err(TestError::Count(5))
        );
    }
}

#[cfg(feature = "async")]
mod async_test {
    use super::*;

    #[kash(disk)]
    async fn async_kash_disk(n: u32) -> Result<u32, TestError> {
        if n < 5 {
            Ok(n)
        } else {
            Err(TestError::Count(n))
        }
    }

    #[tokio::test]
    async fn test_async_kash_disk() {
        assert_eq!(async_kash_disk(1).await, Ok(1));
        assert_eq!(async_kash_disk(1).await, Ok(1));
        assert_eq!(async_kash_disk(5).await, Err(TestError::Count(5)));
        assert_eq!(async_kash_disk(6).await, Err(TestError::Count(6)));
    }
}

#[kash(disk, ttl = "1", option)]
fn kash_disk_optional(n: u32) -> Result<Option<u32>, TestError> {
    if n < 5 {
        Ok(Some(n))
    } else {
        Err(TestError::Count(n))
    }
}

#[test]
fn test_kash_disk_optional() {
    assert_eq!(kash_disk_optional(1), Ok(Some(1)));
    assert_eq!(kash_disk_optional(1), Ok(Some(1)));
    assert_eq!(kash_disk_optional(5), Err(TestError::Count(5)));
    assert_eq!(kash_disk_optional(6), Err(TestError::Count(6)));
}

// Each function counts how often its body runs, so a cache hit and a recompute can be
// told apart. Disk caches outlive the test run, so each test clears its cache first.
mod counted {
    use super::*;
    use kash::IOKash;
    use std::sync::atomic::{AtomicU32, Ordering::SeqCst};
    use std::thread::sleep;
    use std::time::Duration;

    static RESULT_CALLS: AtomicU32 = AtomicU32::new(0);
    #[kash(disk)]
    fn disk_result(n: u32) -> Result<u32, TestError> {
        RESULT_CALLS.fetch_add(1, SeqCst);
        if n < 5 {
            Ok(n)
        } else {
            Err(TestError::Count(n))
        }
    }

    #[test]
    fn caches_only_ok_and_prime_refreshes() {
        DISK_RESULT.clear().unwrap();
        assert_eq!(disk_result(1), Ok(1));
        assert_eq!(disk_result(1), Ok(1));
        assert_eq!(RESULT_CALLS.load(SeqCst), 1);
        assert_eq!(disk_result(7), Err(TestError::Count(7)));
        assert_eq!(disk_result(7), Err(TestError::Count(7)));
        assert_eq!(RESULT_CALLS.load(SeqCst), 3);
        assert_eq!(DISK_RESULT.get(&7).unwrap(), None);

        assert_eq!(disk_result_prime_cache(1), Ok(1));
        assert_eq!(disk_result_no_cache(1), Ok(1));
        assert_eq!(RESULT_CALLS.load(SeqCst), 5);
        assert_eq!(DISK_RESULT.get(&1).unwrap(), Some(1));
    }

    static OPTION_CALLS: AtomicU32 = AtomicU32::new(0);
    #[kash(disk, option)]
    fn disk_option(n: u32) -> Result<Option<u32>, TestError> {
        OPTION_CALLS.fetch_add(1, SeqCst);
        Ok((n < 5).then_some(n))
    }

    #[test]
    fn option_caches_only_some() {
        DISK_OPTION.clear().unwrap();
        assert_eq!(disk_option(1), Ok(Some(1)));
        assert_eq!(disk_option(1), Ok(Some(1)));
        assert_eq!(disk_option(7), Ok(None));
        assert_eq!(disk_option(7), Ok(None));
        assert_eq!(OPTION_CALLS.load(SeqCst), 3);
        assert_eq!(disk_option_prime_cache(1), Ok(Some(1)));
        assert_eq!(OPTION_CALLS.load(SeqCst), 4);
    }

    static TTL_CALLS: AtomicU32 = AtomicU32::new(0);
    #[kash(disk, ttl = "1")]
    fn disk_ttl(n: u32) -> Result<u32, TestError> {
        Ok(TTL_CALLS.fetch_add(1, SeqCst) + n)
    }

    #[test]
    fn ttl_expires_values() {
        DISK_TTL.clear().unwrap();
        assert_eq!(disk_ttl(10), Ok(10));
        assert_eq!(disk_ttl(10), Ok(10));
        sleep(Duration::from_millis(1100));
        assert_eq!(disk_ttl(10), Ok(11));
        assert_eq!(disk_ttl(10), Ok(11));
    }

    #[kash(disk(dir = "target/kash-disk-tests"))]
    fn disk_in_dir(n: u32) -> Result<u32, TestError> {
        Ok(n)
    }

    #[test]
    fn dir_is_used() {
        assert_eq!(disk_in_dir(1), Ok(1));
        assert!(std::path::Path::new("target/kash-disk-tests/DISK_IN_DIR_v2").is_file());
    }

    struct Offset(u32);
    static METHOD_CALLS: AtomicU32 = AtomicU32::new(0);
    static SHARED_CALLS: AtomicU32 = AtomicU32::new(0);
    impl Offset {
        #[kash(
            disk,
            in_impl,
            key(ty = "String", expr = r#"format!("{}-{n}", self.0)"#)
        )]
        fn add(&self, n: u32) -> Result<u32, TestError> {
            METHOD_CALLS.fetch_add(1, SeqCst);
            Ok(self.0 + n)
        }

        #[kash(disk, in_impl)]
        fn add_shared(&self, n: u32) -> Result<u32, TestError> {
            SHARED_CALLS.fetch_add(1, SeqCst);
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

    static NO_ARGS_CALLS: AtomicU32 = AtomicU32::new(0);
    #[kash(disk)]
    fn disk_no_args() -> Result<u32, TestError> {
        Ok(NO_ARGS_CALLS.fetch_add(1, SeqCst))
    }

    #[test]
    fn function_without_arguments() {
        DISK_NO_ARGS.clear().unwrap();
        assert_eq!(disk_no_args(), Ok(0));
        assert_eq!(disk_no_args(), Ok(0));
        assert_eq!(disk_no_args_prime_cache(), Ok(1));
        assert_eq!(disk_no_args(), Ok(1));
        assert_eq!(NO_ARGS_CALLS.load(SeqCst), 2);
    }

    static STR_CALLS: AtomicU32 = AtomicU32::new(0);
    #[kash(disk)]
    fn disk_str_len(s: &str) -> Result<usize, TestError> {
        STR_CALLS.fetch_add(1, SeqCst);
        Ok(s.len())
    }

    #[test]
    fn str_arguments() {
        DISK_STR_LEN.clear().unwrap();
        assert_eq!(disk_str_len("abc"), Ok(3));
        assert_eq!(disk_str_len(&String::from("abc")), Ok(3));
        assert_eq!(disk_str_len("de"), Ok(2));
        assert_eq!(STR_CALLS.load(SeqCst), 2);
        assert_eq!(DISK_STR_LEN.get(&"abc".to_string()).unwrap(), Some(3));
    }

    #[cfg(feature = "async")]
    mod async_fns {
        use super::*;

        static CALLS: AtomicU32 = AtomicU32::new(0);
        struct Offset(u32);
        impl Offset {
            #[kash(
                disk,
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
        #[kash(disk)]
        async fn async_disk_no_args() -> Result<u32, TestError> {
            Ok(NO_ARGS_CALLS.fetch_add(1, SeqCst))
        }

        #[tokio::test]
        async fn function_without_arguments() {
            // the first call creates the cache; start from an empty one
            async_disk_no_args().await.unwrap();
            let cache = ASYNC_DISK_NO_ARGS.get().unwrap();
            cache.clear().unwrap();
            NO_ARGS_CALLS.store(10, SeqCst);

            assert_eq!(async_disk_no_args().await, Ok(10));
            assert_eq!(async_disk_no_args().await, Ok(10));
            assert_eq!(async_disk_no_args_prime_cache().await, Ok(11));
            assert_eq!(async_disk_no_args().await, Ok(11));
            assert_eq!(NO_ARGS_CALLS.load(SeqCst), 12);
        }

        #[tokio::test]
        async fn in_impl_method_with_self() {
            // the first call creates the cache; start from an empty one
            Offset(0).async_add(0).await.unwrap();
            let cache = Offset::async_add_get_cache_ident().get().unwrap();
            cache.clear().unwrap();
            CALLS.store(0, SeqCst);

            assert_eq!(Offset(1).async_add(1).await, Ok(2));
            assert_eq!(Offset(1).async_add(1).await, Ok(2));
            assert_eq!(Offset(2).async_add(1).await, Ok(3));
            assert_eq!(Offset(2).async_add(7).await, Err(TestError::Count(7)));
            assert_eq!(Offset(2).async_add(7).await, Err(TestError::Count(7)));
            assert_eq!(CALLS.load(SeqCst), 4);
            assert_eq!(Offset(1).async_add_prime_cache(1).await, Ok(2));
            assert_eq!(CALLS.load(SeqCst), 5);
            assert_eq!(cache.get(&"1-1".to_string()).unwrap(), Some(2));
        }
    }
}
