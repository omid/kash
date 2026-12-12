#![cfg(feature = "disk_store")]
#![allow(
    clippy::unused_async,
    clippy::unused_async_trait_impl,
    clippy::unwrap_used,
    clippy::unnecessary_wraps,
    clippy::arithmetic_side_effects
)]

use kash::{DiskCacheError, kash};
use serde::{Deserialize, Serialize, Serializer};
use std::sync::atomic::{AtomicU32, Ordering};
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

mod shadowed {
    // a local item named `kash`, which relative `kash::` paths in the generated code resolved to
    mod kash {}

    #[::kash::kash(disk)]
    pub fn shadowed(n: u32) -> Result<u32, super::TestError> {
        Ok(n)
    }
}

#[test]
fn generated_code_ignores_local_items_named_kash() {
    assert_eq!(shadowed::shadowed(1), Ok(1));
    assert_eq!(shadowed::shadowed(1), Ok(1));
}

mod same_name_a {
    use super::*;

    #[kash(disk)]
    pub fn same_name(n: u32) -> Result<u32, TestError> {
        Ok(n)
    }
}

mod same_name_b {
    use super::*;

    #[kash(disk)]
    pub fn same_name(n: u32) -> Result<String, TestError> {
        Ok(format!("b{n}"))
    }
}

#[test]
fn same_named_functions_of_different_modules_have_their_own_cache() {
    for _ in 0..2 {
        assert_eq!(same_name_a::same_name(1), Ok(1));
        assert_eq!(same_name_b::same_name(1), Ok("b1".to_string()));
    }
}

/// A value the disk store fails to save
#[derive(Clone, Debug, PartialEq, Deserialize)]
struct Unserializable(u32);

impl Serialize for Unserializable {
    fn serialize<S: Serializer>(&self, _: S) -> Result<S::Ok, S::Error> {
        Err(serde::ser::Error::custom("can't"))
    }
}

static UNSERIALIZABLE_CALLS: AtomicU32 = AtomicU32::new(0);

#[kash(disk)]
fn unserializable(n: u32) -> Result<Unserializable, TestError> {
    UNSERIALIZABLE_CALLS.fetch_add(1, Ordering::SeqCst);
    Ok(Unserializable(n))
}

#[test]
fn a_value_the_store_fails_to_save_is_still_returned() {
    assert_eq!(unserializable(1), Ok(Unserializable(1)));
    assert_eq!(unserializable(1), Ok(Unserializable(1)));
    // not cached, so computed both times
    assert_eq!(UNSERIALIZABLE_CALLS.load(Ordering::SeqCst), 2);
}

/// A relative path, so the test can make it a file, on which no cache can be created
const RETRY_DIR: &str = "target/kash-tests/retry-after-a-failed-build";

#[kash(disk(dir = "target/kash-tests/retry-after-a-failed-build"))]
fn retried(n: u32) -> Result<u32, TestError> {
    Ok(n)
}

#[test]
fn a_cache_that_failed_to_build_is_built_on_the_next_call() {
    let _ = std::fs::remove_dir_all(RETRY_DIR);
    std::fs::create_dir_all("target/kash-tests").unwrap();
    std::fs::write(RETRY_DIR, b"").unwrap();
    // the cache can't be created, so the function runs uncached
    assert_eq!(retried(1), Ok(1));
    assert!(RETRIED.get().is_err());

    std::fs::remove_file(RETRY_DIR).unwrap();
    assert_eq!(retried(1), Ok(1));
    assert_eq!(retried(1), Ok(1));
    assert!(RETRIED.get().is_ok());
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
        DISK_RESULT.get().unwrap().clear().unwrap();
        assert_eq!(disk_result(1), Ok(1));
        assert_eq!(disk_result(1), Ok(1));
        assert_eq!(RESULT_CALLS.load(SeqCst), 1);
        assert_eq!(disk_result(7), Err(TestError::Count(7)));
        assert_eq!(disk_result(7), Err(TestError::Count(7)));
        assert_eq!(RESULT_CALLS.load(SeqCst), 3);
        assert_eq!(DISK_RESULT.get().unwrap().get(&7).unwrap(), None);

        assert_eq!(disk_result_prime_cache(1), Ok(1));
        assert_eq!(disk_result_no_cache(1), Ok(1));
        assert_eq!(RESULT_CALLS.load(SeqCst), 5);
        assert_eq!(DISK_RESULT.get().unwrap().get(&1).unwrap(), Some(1));
    }

    static OPTION_CALLS: AtomicU32 = AtomicU32::new(0);
    #[kash(disk, option)]
    fn disk_option(n: u32) -> Result<Option<u32>, TestError> {
        OPTION_CALLS.fetch_add(1, SeqCst);
        Ok((n < 5).then_some(n))
    }

    #[test]
    fn option_caches_only_some() {
        DISK_OPTION.get().unwrap().clear().unwrap();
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
        DISK_TTL.get().unwrap().clear().unwrap();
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
        assert!(
            std::path::Path::new("target/kash-disk-tests/disk.counted.DISK_IN_DIR_v2").is_file()
        );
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

    static NO_ARGS_CALLS: AtomicU32 = AtomicU32::new(0);
    #[kash(disk)]
    fn disk_no_args() -> Result<u32, TestError> {
        Ok(NO_ARGS_CALLS.fetch_add(1, SeqCst))
    }

    #[test]
    fn function_without_arguments() {
        DISK_NO_ARGS.get().unwrap().clear().unwrap();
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
        DISK_STR_LEN.get().unwrap().clear().unwrap();
        assert_eq!(disk_str_len("abc"), Ok(3));
        assert_eq!(disk_str_len(&String::from("abc")), Ok(3));
        assert_eq!(disk_str_len("de"), Ok(2));
        assert_eq!(STR_CALLS.load(SeqCst), 2);
        assert_eq!(
            DISK_STR_LEN.get().unwrap().get(&"abc".to_string()).unwrap(),
            Some(3)
        );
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

/// A disk cache that can't be created doesn't fail the function: it runs uncached, and the next
/// call tries to create the cache again
mod uncreatable_cache {
    use super::TestError;
    use kash::stores::DiskCacheBuildError;
    use kash::{DiskCache, kash};
    use std::sync::atomic::{AtomicU32, Ordering::SeqCst};

    const DIR: &str = "target/kash-tests/uncreatable-cache";

    /// Another handle on the file of the cache named `name`, like another process using it:
    /// redb's default `ConcurrencyMode::ExclusiveWriter` lets one handle at a time open it. The
    /// cache starts empty, as the values of an earlier run would be hits
    fn open_elsewhere(name: &str) -> DiskCache<u32, u32> {
        let _ = std::fs::remove_file(format!("{DIR}/{name}_v2"));
        DiskCache::new(name)
            .set_disk_directory(DIR)
            .build()
            .unwrap()
    }

    static IN_USE_CALLS: AtomicU32 = AtomicU32::new(0);

    #[kash(disk(dir = "target/kash-tests/uncreatable-cache"), name = "in_use")]
    fn in_use(n: u32) -> Result<u32, TestError> {
        IN_USE_CALLS.fetch_add(1, SeqCst);
        Ok(n)
    }

    #[test]
    fn a_cache_open_elsewhere_runs_the_function_uncached() {
        let elsewhere = open_elsewhere("IN_USE");
        assert_eq!(in_use(1), Ok(1));
        assert_eq!(in_use(1), Ok(1));
        assert_eq!(IN_USE_CALLS.load(SeqCst), 2);
        assert!(matches!(
            IN_USE.get(),
            Err(DiskCacheBuildError::ConnectionError(_))
        ));

        // once the other handle is gone, the next call creates the cache
        drop(elsewhere);
        assert_eq!(in_use(1), Ok(1));
        assert_eq!(in_use(1), Ok(1));
        assert_eq!(IN_USE_CALLS.load(SeqCst), 3);
    }

    static NOT_A_CACHE_CALLS: AtomicU32 = AtomicU32::new(0);

    #[kash(
        disk(dir = "target/kash-tests/uncreatable-cache"),
        name = "not_a_cache"
    )]
    fn not_a_cache(n: u32) -> Result<u32, TestError> {
        NOT_A_CACHE_CALLS.fetch_add(1, SeqCst);
        Ok(n)
    }

    #[test]
    fn a_file_that_is_not_a_cache_runs_the_function_uncached() {
        std::fs::create_dir_all(DIR).unwrap();
        std::fs::write(format!("{DIR}/NOT_A_CACHE_v2"), b"not a redb database").unwrap();
        assert_eq!(not_a_cache(1), Ok(1));
        assert_eq!(not_a_cache(1), Ok(1));
        assert_eq!(NOT_A_CACHE_CALLS.load(SeqCst), 2);
        assert!(matches!(
            NOT_A_CACHE.get(),
            Err(DiskCacheBuildError::ConnectionError(_))
        ));
    }

    #[cfg(feature = "async")]
    mod async_fns {
        use super::{TestError, open_elsewhere};
        use kash::kash;
        use std::sync::atomic::{AtomicU32, Ordering::SeqCst};

        static ASYNC_IN_USE_CALLS: AtomicU32 = AtomicU32::new(0);

        #[kash(
            disk(dir = "target/kash-tests/uncreatable-cache"),
            name = "async_in_use"
        )]
        async fn async_in_use(n: u32) -> Result<u32, TestError> {
            ASYNC_IN_USE_CALLS.fetch_add(1, SeqCst);
            Ok(n)
        }

        #[tokio::test]
        async fn a_cache_open_elsewhere_runs_the_function_uncached() {
            let _elsewhere = open_elsewhere("ASYNC_IN_USE");
            assert_eq!(async_in_use(1).await, Ok(1));
            assert_eq!(async_in_use(1).await, Ok(1));
            assert_eq!(ASYNC_IN_USE_CALLS.load(SeqCst), 2);
            assert!(ASYNC_IN_USE.get().is_none());
        }
    }
}

/// How disk caches fail today. These tests pass while the failures last: fixing one means
/// changing its test too.
mod expected_failures {
    use super::TestError;
    use kash::{IOKash, kash};
    use std::sync::atomic::{AtomicU32, Ordering::SeqCst};

    const DIR: &str = "target/kash-tests/expected-failures";

    static MULTI_WRITER_CALLS: AtomicU32 = AtomicU32::new(0);

    #[kash(
        disk(
            dir = "target/kash-tests/expected-failures",
            connection_config = r#"{
                let mut config = redb::Builder::new();
                config.set_concurrency_mode(redb::ConcurrencyMode::MultiWriter);
                config
            }"#
        ),
        name = "multi_writer"
    )]
    fn multi_writer(n: u32) -> Result<u32, TestError> {
        MULTI_WRITER_CALLS.fetch_add(1, SeqCst);
        Ok(n)
    }

    /// In its multi-process modes redb refuses the non-durable commits kash makes, so every write
    /// fails, and the function is never cached
    #[test]
    fn a_multi_writer_cache_never_caches() {
        let _ = std::fs::remove_file(format!("{DIR}/MULTI_WRITER_v2"));
        assert_eq!(multi_writer(1), Ok(1));
        assert_eq!(multi_writer(1), Ok(1));
        assert_eq!(MULTI_WRITER_CALLS.load(SeqCst), 2);
        assert!(MULTI_WRITER.get().unwrap().set(1, 1).is_err());
    }
}
