#![allow(
    clippy::arithmetic_side_effects,
    clippy::unused_async,
    clippy::needless_pass_by_value,
    clippy::unnecessary_wraps,
    clippy::unwrap_used
)]
use kash::kash;
use std::sync::Arc;
use std::thread::{self, sleep};
use std::time::Duration;

#[kash]
fn fib0(n: u32) -> u32 {
    if n == 0 || n == 1 {
        return n;
    }
    fib0(n - 1) + fib0(n - 2)
}

#[test]
fn test_unbound_cache() {
    fib0(20);
    {
        FIB0.run_pending_tasks();
        let cache_size = FIB0.entry_count();
        assert_eq!(21, cache_size);
    }
}

#[kash(size = "3")]
fn fib1(n: u32) -> u32 {
    if n == 0 || n == 1 {
        return n;
    }
    fib1(n - 1) + fib1(n - 2)
}

#[test]
fn test_sized_cache() {
    fib1(20);
    {
        FIB1.run_pending_tasks();
        let cache_size = FIB1.entry_count();
        assert_eq!(3, cache_size);
        let items = FIB1.iter().collect::<Vec<_>>();
        assert_eq!(3, items.len());
    }
}

#[kash(size = "1")]
fn string_1(a: String, b: String) -> String {
    a + &b
}

#[test]
fn test_string_cache() {
    string_1("a".into(), "b".into());
    STRING_1.run_pending_tasks();
    assert_eq!(1, STRING_1.entry_count());
}

#[kash(
    size = "2",
    key(ty = "String", expr = r#"format!("{a}{b}")"#),
    eviction_policy = "lru"
)]
fn sized_key(a: &str, b: &str) -> usize {
    let size = a.len() + b.len();
    sleep(Duration::new(size as u64, 0));
    size
}

#[test]
fn test_sized_cache_key() {
    sized_key("a", "1");
    sized_key("a", "1");
    // assert_eq!(1, cache.cache_misses().unwrap());
    // assert_eq!(1, cache.cache_hits().unwrap());
    SIZED_KEY.run_pending_tasks();
    assert_eq!(1, SIZED_KEY.entry_count());
    sized_key("a", "2");
    // assert_eq!(2, cache.cache_hits().unwrap());
    SIZED_KEY.run_pending_tasks();
    assert_eq!(2, SIZED_KEY.entry_count());

    let (keys, values): (Vec<_>, Vec<_>) = SIZED_KEY.into_iter().unzip();
    assert!(keys.contains(&Arc::new("a1".to_string())));
    assert!(keys.contains(&Arc::new("a2".to_string())));
    assert_eq!(vec![2, 2], values);

    sized_key("a", "3");
    SIZED_KEY.run_pending_tasks();
    assert_eq!(2, SIZED_KEY.entry_count());

    let (keys, values): (Vec<_>, Vec<_>) = SIZED_KEY.into_iter().unzip();
    assert!(keys.contains(&Arc::new("a3".to_string())));
    assert!(keys.contains(&Arc::new("a2".to_string())));
    assert_eq!(vec![2, 2], values);

    sized_key("a", "4");
    sized_key("a", "5");
    SIZED_KEY.run_pending_tasks();
    assert_eq!(2, SIZED_KEY.entry_count());

    let (keys, values): (Vec<_>, Vec<_>) = SIZED_KEY.into_iter().unzip();
    assert!(keys.contains(&Arc::new("a4".to_string())));
    assert!(keys.contains(&Arc::new("a5".to_string())));
    assert_eq!(vec![2, 2], values);

    sized_key("a", "67");
    sized_key("a", "8");
    SIZED_KEY.run_pending_tasks();
    assert_eq!(2, SIZED_KEY.entry_count());

    let (keys, values): (Vec<_>, Vec<_>) = SIZED_KEY.into_iter().unzip();
    assert!(keys.contains(&Arc::new("a67".to_string())));
    assert!(keys.contains(&Arc::new("a8".to_string())));
    assert!(values.contains(&2));
    assert!(values.contains(&3));
}

#[kash(result)]
fn test_result_key(n: u32) -> Result<u32, ()> {
    if n < 5 { Ok(n) } else { Err(()) }
}

#[test]
fn cache_result_key() {
    assert!(test_result_key(2).is_ok());
    assert!(test_result_key(4).is_ok());
    assert!(test_result_key(6).is_err());
    assert!(test_result_key(6).is_err());
    assert!(test_result_key(2).is_ok());
    assert!(test_result_key(4).is_ok());
    TEST_RESULT_KEY.run_pending_tasks();
    assert_eq!(2, TEST_RESULT_KEY.entry_count());
}

#[kash(result)]
fn test_result_no_default(n: u32) -> Result<u32, ()> {
    if n < 5 { Ok(n) } else { Err(()) }
}

#[test]
fn cache_result_no_default() {
    assert!(test_result_no_default(2).is_ok());
    assert!(test_result_no_default(4).is_ok());
    assert!(test_result_no_default(6).is_err());
    assert!(test_result_no_default(6).is_err());
    assert!(test_result_no_default(2).is_ok());
    assert!(test_result_no_default(4).is_ok());
    TEST_RESULT_NO_DEFAULT.run_pending_tasks();
    assert_eq!(2, TEST_RESULT_NO_DEFAULT.entry_count());
}

#[kash(
    size = "2",
    key(ty = "String", expr = r#"format!("{a}/{b}")"#),
    eviction_policy = "lru"
)]
fn slow_small_cache(a: &str, b: &str) -> String {
    sleep(Duration::new(1, 0));
    format!("{a}:{b}")
}

#[test]
/// This is a regression test to confirm that racing cache sets on a `SizedCache`
/// do not cause duplicates to exist in the internal `order`. See issue #7
fn test_racing_duplicate_keys_do_not_duplicate_sized_cache_ordering() {
    let a = thread::spawn(|| slow_small_cache("a", "b"));
    sleep(Duration::new(0, 500_000));
    let b = thread::spawn(|| slow_small_cache("a", "b"));
    a.join().unwrap();
    b.join().unwrap();
    // At this point, the cache should have a size of one since the keys are the same
    // and the internal `order` list should also have one item.
    // Since the method's cache has a capacity of 2, caching two more unique keys should
    // force the full eviction of the original values.
    slow_small_cache("c", "d");
    slow_small_cache("e", "f");
    slow_small_cache("g", "h");
}

#[kash(option)]
fn proc_kash_option(n: u32) -> Option<Vec<u32>> {
    (n < 5).then(|| vec![n])
}

#[test]
fn test_proc_kash_option() {
    assert!(proc_kash_option(2).is_some());
    assert!(proc_kash_option(4).is_some());
    assert!(proc_kash_option(1).is_some());
    assert!(proc_kash_option(6).is_none());
    assert!(proc_kash_option(6).is_none());
    assert!(proc_kash_option(2).is_some());
    assert!(proc_kash_option(1).is_some());
    assert!(proc_kash_option(4).is_some());
    PROC_KASH_OPTION.run_pending_tasks();
    assert_eq!(3, PROC_KASH_OPTION.entry_count());
}

#[kash]
fn test_result_missing_result_arm(n: u32) -> Result<u32, ()> {
    Ok(n)
}

#[kash]
fn test_result_key_missing_result_arm(n: u32) -> Result<u32, ()> {
    Ok(n)
}

#[allow(unused_mut)]
#[kash]
fn mutable_args(mut a: i32, mut b: i32) -> (i32, i32) {
    a += 1;
    b += 1;
    (a, b)
}

#[test]
fn test_mutable_args() {
    assert_eq!((2, 2), mutable_args(1, 1));
    assert_eq!((2, 2), mutable_args(1, 1));
}

#[allow(unused_mut)]
#[kash]
fn mutable_args_str(mut a: String) -> String {
    a.push_str("-ok");
    a
}

#[test]
fn test_mutable_args_str() {
    assert_eq!("a-ok", mutable_args_str(String::from("a")));
    assert_eq!("a-ok", mutable_args_str(String::from("a")));
}

#[kash(result, ttl = "1")]
fn always_failing() -> Result<String, ()> {
    Err(())
}

// Each function below counts how often its body runs, so a cache hit and a recompute
// can be told apart. Every test owns its function, since tests run in parallel.
mod counted {
    use super::*;
    use std::sync::atomic::{AtomicU32, Ordering::SeqCst};

    static PLAIN_CALLS: AtomicU32 = AtomicU32::new(0);
    #[kash]
    fn plain(n: u32) -> u32 {
        PLAIN_CALLS.fetch_add(1, SeqCst) + n * 100
    }

    #[test]
    fn plain_caches_per_key_and_prime_refreshes() {
        assert_eq!(plain(1), 100);
        assert_eq!(plain(1), 100);
        assert_eq!(plain(2), 201);
        assert_eq!(PLAIN_CALLS.load(SeqCst), 2);

        assert_eq!(plain_prime_cache(1), 102, "prime always runs the body");
        assert_eq!(plain(1), 102, "and stores its result");
        assert_eq!(plain_no_cache(1), 103, "no_cache always runs the body");
        assert_eq!(plain(1), 102, "and does not touch the cache");
        assert_eq!(PLAIN_CALLS.load(SeqCst), 4);
    }

    static RESULT_CALLS: AtomicU32 = AtomicU32::new(0);
    #[kash(result)]
    fn result(n: u32) -> Result<u32, String> {
        RESULT_CALLS.fetch_add(1, SeqCst);
        if n < 5 { Ok(n) } else { Err(format!("{n}")) }
    }

    #[test]
    fn result_caches_only_ok() {
        assert_eq!(result(1), Ok(1));
        assert_eq!(result(1), Ok(1));
        assert_eq!(RESULT_CALLS.load(SeqCst), 1);
        assert_eq!(result(7), Err("7".into()));
        assert_eq!(result(7), Err("7".into()));
        assert_eq!(RESULT_CALLS.load(SeqCst), 3);

        assert_eq!(result_prime_cache(7), Err("7".into()));
        assert_eq!(result(1), Ok(1), "a failed prime keeps the cached value");
        assert_eq!(RESULT_CALLS.load(SeqCst), 4);
        assert!(!RESULT.contains_key(&7));
    }

    static WHOLE_CALLS: AtomicU32 = AtomicU32::new(0);
    #[kash]
    fn whole_result(n: u32) -> Result<u32, String> {
        WHOLE_CALLS.fetch_add(1, SeqCst);
        if n < 5 { Ok(n) } else { Err(format!("{n}")) }
    }

    #[test]
    fn without_result_errors_are_cached_too() {
        assert_eq!(whole_result(7), Err("7".into()));
        assert_eq!(whole_result(7), Err("7".into()));
        assert_eq!(whole_result(1), Ok(1));
        assert_eq!(whole_result(1), Ok(1));
        assert_eq!(WHOLE_CALLS.load(SeqCst), 2);
    }

    static OPTION_CALLS: AtomicU32 = AtomicU32::new(0);
    #[kash(option)]
    fn option(n: u32) -> Option<u32> {
        OPTION_CALLS.fetch_add(1, SeqCst);
        (n < 5).then_some(n)
    }

    #[test]
    fn option_caches_only_some() {
        assert_eq!(option(1), Some(1));
        assert_eq!(option(1), Some(1));
        assert_eq!(OPTION_CALLS.load(SeqCst), 1);
        assert_eq!(option(7), None);
        assert_eq!(option(7), None);
        assert_eq!(OPTION_CALLS.load(SeqCst), 3);
        assert_eq!(option_prime_cache(1), Some(1));
        assert_eq!(OPTION_CALLS.load(SeqCst), 4);
    }

    static TTL_CALLS: AtomicU32 = AtomicU32::new(0);
    #[kash(ttl = "1")]
    fn with_ttl(n: u32) -> u32 {
        TTL_CALLS.fetch_add(1, SeqCst) + n
    }

    #[test]
    fn ttl_expires_values() {
        assert_eq!(with_ttl(10), 10);
        assert_eq!(with_ttl(10), 10);
        sleep(Duration::from_millis(1100));
        assert_eq!(with_ttl(10), 11);
        assert_eq!(with_ttl(10), 11);
    }

    static KEYED_CALLS: AtomicU32 = AtomicU32::new(0);
    #[kash(key(ty = "u32", expr = "a + b"))]
    fn keyed(a: u32, b: u32) -> u32 {
        KEYED_CALLS.fetch_add(1, SeqCst);
        a * 10 + b
    }

    #[test]
    fn custom_key_decides_what_is_shared() {
        assert_eq!(keyed(1, 2), 12);
        assert_eq!(keyed(2, 1), 12, "same key, so the cached value");
        assert_eq!(keyed(3, 0), 12);
        assert_eq!(keyed(0, 4), 4);
        assert_eq!(KEYED_CALLS.load(SeqCst), 2);
    }

    static NAMED_CALLS: AtomicU32 = AtomicU32::new(0);
    #[kash(name = "renamed_cache")]
    fn named(n: u32) -> u32 {
        NAMED_CALLS.fetch_add(1, SeqCst);
        n
    }

    #[test]
    fn name_sets_the_static() {
        assert_eq!(named(3), 3);
        assert!(RENAMED_CACHE.contains_key(&3));
        RENAMED_CACHE.invalidate(&3);
        assert_eq!(named(3), 3);
        assert_eq!(NAMED_CALLS.load(SeqCst), 2);
    }

    struct Adder(u32);
    static METHOD_CALLS: AtomicU32 = AtomicU32::new(0);
    impl Adder {
        #[kash(in_impl, key(ty = "(u32, u32)", expr = "(self.0, n)"))]
        fn add(&self, n: u32) -> u32 {
            METHOD_CALLS.fetch_add(1, SeqCst);
            self.0 + n
        }
    }

    #[test]
    fn in_impl_method_with_self_in_the_key() {
        assert_eq!(Adder(1).add(1), 2);
        assert_eq!(Adder(1).add(1), 2);
        assert_eq!(Adder(2).add(1), 3);
        assert_eq!(METHOD_CALLS.load(SeqCst), 2);
        assert_eq!(Adder(2).add_prime_cache(1), 3);
        assert_eq!(METHOD_CALLS.load(SeqCst), 3);
    }

    static STR_CALLS: AtomicU32 = AtomicU32::new(0);
    #[kash]
    fn str_len(s: &str) -> usize {
        STR_CALLS.fetch_add(1, SeqCst);
        s.len()
    }

    #[test]
    fn str_arguments_are_keyed_as_strings() {
        assert_eq!(str_len("abc"), 3);
        assert_eq!(str_len(&String::from("abc")), 3);
        assert_eq!(str_len("de"), 2);
        assert_eq!(STR_CALLS.load(SeqCst), 2);
        assert!(STR_LEN.contains_key(&"abc".to_string()));
    }

    static SLICE_CALLS: AtomicU32 = AtomicU32::new(0);
    #[kash]
    fn slice_sum(xs: &[u32], factor: u32) -> u32 {
        SLICE_CALLS.fetch_add(1, SeqCst);
        xs.iter().sum::<u32>() * factor
    }

    #[test]
    #[allow(clippy::useless_vec)]
    fn slice_arguments_are_keyed_as_vecs() {
        assert_eq!(slice_sum(&[1, 2], 10), 30);
        assert_eq!(slice_sum(&vec![1, 2], 10), 30);
        assert_eq!(slice_sum(&[1, 2], 1), 3);
        assert_eq!(slice_sum(&[2, 1], 10), 30);
        assert_eq!(SLICE_CALLS.load(SeqCst), 3);
        assert!(SLICE_SUM.contains_key(&(vec![1, 2], 10)));
    }

    static OWNED_CALLS: AtomicU32 = AtomicU32::new(0);
    #[allow(clippy::trivially_copy_pass_by_ref)]
    #[kash]
    fn owned_and_borrowed(a: String, b: &String, c: &u32) -> String {
        OWNED_CALLS.fetch_add(1, SeqCst);
        format!("{a}{b}{c}")
    }

    #[test]
    fn sized_arguments_keep_their_key_type() {
        let b = String::from("b");
        assert_eq!(owned_and_borrowed("a".into(), &b, &1), "ab1");
        assert_eq!(owned_and_borrowed("a".into(), &b, &1), "ab1");
        assert_eq!(OWNED_CALLS.load(SeqCst), 1);
        let _: &kash::moka::sync::Cache<(String, String, u32), String> = &OWNED_AND_BORROWED;
    }

    static SHARED_CALLS: AtomicU32 = AtomicU32::new(0);
    impl Adder {
        #[kash(in_impl)]
        fn add_shared(&self, n: u32) -> u32 {
            SHARED_CALLS.fetch_add(1, SeqCst);
            self.0 + n
        }
    }

    #[test]
    fn in_impl_default_key_ignores_self() {
        assert_eq!(Adder(1).add_shared(1), 2);
        assert_eq!(
            Adder(2).add_shared(1),
            2,
            "the default key is the arguments only"
        );
        assert_eq!(Adder(2).add_shared(2), 4);
        assert_eq!(SHARED_CALLS.load(SeqCst), 2);
    }

    static PATH_CALLS: AtomicU32 = AtomicU32::new(0);
    #[kash]
    fn file_name_len(path: &std::path::Path) -> usize {
        PATH_CALLS.fetch_add(1, SeqCst);
        path.file_name().map_or(0, std::ffi::OsStr::len)
    }

    #[test]
    fn path_arguments_are_keyed_as_path_bufs() {
        let path = std::path::Path::new("/tmp/abc.txt");
        assert_eq!(file_name_len(path), 7);
        assert_eq!(file_name_len(&std::path::PathBuf::from("/tmp/abc.txt")), 7);
        assert_eq!(file_name_len(std::path::Path::new("x")), 1);
        assert_eq!(PATH_CALLS.load(SeqCst), 2);
        assert!(FILE_NAME_LEN.contains_key(&path.to_path_buf()));
    }

    #[cfg(feature = "async")]
    mod async_fns {
        use super::*;

        static OPTION_CALLS: AtomicU32 = AtomicU32::new(0);
        #[kash(option)]
        async fn option(n: u32) -> Option<u32> {
            OPTION_CALLS.fetch_add(1, SeqCst);
            (n < 5).then_some(n)
        }

        #[tokio::test]
        async fn option_caches_only_some() {
            assert_eq!(option(1).await, Some(1));
            assert_eq!(option(1).await, Some(1));
            assert_eq!(OPTION_CALLS.load(SeqCst), 1);
            assert_eq!(option(7).await, None);
            assert_eq!(option(7).await, None);
            assert_eq!(OPTION_CALLS.load(SeqCst), 3);
            assert_eq!(option_prime_cache(7).await, None);
            assert_eq!(option_prime_cache(1).await, Some(1));
            assert_eq!(option(1).await, Some(1));
            assert_eq!(OPTION_CALLS.load(SeqCst), 5);
        }

        static RESULT_CALLS: AtomicU32 = AtomicU32::new(0);
        #[kash(result)]
        async fn result(n: u32) -> Result<u32, String> {
            RESULT_CALLS.fetch_add(1, SeqCst);
            if n < 5 { Ok(n) } else { Err(format!("{n}")) }
        }

        #[tokio::test]
        async fn result_caches_only_ok() {
            assert_eq!(result(1).await, Ok(1));
            assert_eq!(result(1).await, Ok(1));
            assert_eq!(result(7).await, Err("7".into()));
            assert_eq!(result(7).await, Err("7".into()));
            assert_eq!(RESULT_CALLS.load(SeqCst), 3);
        }

        static PLAIN_CALLS: AtomicU32 = AtomicU32::new(0);
        #[kash]
        async fn plain(n: u32) -> u32 {
            PLAIN_CALLS.fetch_add(1, SeqCst) + n * 100
        }

        #[tokio::test]
        async fn plain_caches_and_prime_refreshes() {
            assert_eq!(plain(1).await, 100);
            assert_eq!(plain(1).await, 100);
            assert_eq!(plain_prime_cache(1).await, 101);
            assert_eq!(plain(1).await, 101);
            assert_eq!(PLAIN_CALLS.load(SeqCst), 2);
        }
    }
}

static WILD_CALLS: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

#[kash]
fn ignores_first(_: &str, n: u32) -> u32 {
    WILD_CALLS.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    n
}

#[kash]
#[allow(clippy::toplevel_ref_arg)]
fn by_ref(ref s: String) -> usize {
    s.len()
}

#[kash]
fn bound_whole(pair @ (a, _): (u32, u32)) -> u32 {
    a + pair.1
}

#[test]
fn arguments_bound_by_patterns_are_passed_on_and_keyed() {
    let calls = || WILD_CALLS.load(std::sync::atomic::Ordering::SeqCst);
    assert_eq!(ignores_first("a", 1), 1);
    assert_eq!(ignores_first("a", 1), 1);
    assert_eq!(calls(), 1);
    // the ignored argument is still part of the key
    assert_eq!(ignores_first("b", 1), 1);
    assert_eq!(calls(), 2);

    assert_eq!(by_ref("abc".to_string()), 3);
    assert_eq!(by_ref("abc".to_string()), 3);
    assert_eq!(bound_whole((1, 2)), 3);
    assert_eq!(bound_whole((1, 2)), 3);
}

#[kash(key(ty = "&'static str", expr = "name"))]
fn by_static_name(name: &'static str) -> usize {
    name.len()
}

#[test]
fn a_custom_key_type_is_used_as_written() {
    assert_eq!(by_static_name("abc"), 3);
    assert_eq!(by_static_name("abc"), 3);
    BY_STATIC_NAME.run_pending_tasks();
    assert_eq!(BY_STATIC_NAME.entry_count(), 1);
    assert!(BY_STATIC_NAME.contains_key("abc"));
}

static TTL_OVER_1000_YEARS_CALLS: std::sync::atomic::AtomicU32 =
    std::sync::atomic::AtomicU32::new(0);

#[kash(ttl = "u64::MAX")]
fn ttl_over_1000_years(n: u32) -> u32 {
    TTL_OVER_1000_YEARS_CALLS.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    n
}

/// moka refuses a ttl over 1000 years, so it's capped at that, which is as good as forever
#[test]
fn a_ttl_over_1000_years_is_capped_at_1000_years() {
    assert_eq!(ttl_over_1000_years(1), 1);
    assert_eq!(ttl_over_1000_years(1), 1);
    assert_eq!(
        TTL_OVER_1000_YEARS_CALLS.load(std::sync::atomic::Ordering::SeqCst),
        1
    );
    assert_eq!(
        TTL_OVER_1000_YEARS.policy().time_to_live(),
        Some(Duration::from_hours(1_000 * 365 * 24))
    );
}

/// Calls at once on a key that isn't cached yet run the function once, and all get its value
mod concurrent_misses {
    use kash::kash;
    use std::sync::atomic::{AtomicU32, Ordering::SeqCst};
    use std::sync::{Arc, Barrier};
    use std::time::Duration;

    const CALLERS: usize = 16;
    /// How long the functions take, long enough for all callers to miss
    const SLOW: Duration = Duration::from_millis(100);

    /// Calls `f` from `CALLERS` threads at once
    fn at_once(f: fn()) {
        let barrier = Arc::new(Barrier::new(CALLERS));
        let threads: Vec<_> = (0..CALLERS)
            .map(|_| {
                let barrier = Arc::clone(&barrier);
                std::thread::spawn(move || {
                    barrier.wait();
                    f();
                })
            })
            .collect();
        for thread in threads {
            thread.join().unwrap();
        }
    }

    static PLAIN_CALLS: AtomicU32 = AtomicU32::new(0);

    #[kash]
    fn plain(n: u32) -> u32 {
        PLAIN_CALLS.fetch_add(1, SeqCst);
        std::thread::sleep(SLOW);
        n
    }

    #[test]
    fn plain_runs_once() {
        at_once(|| assert_eq!(plain(1), 1));
        assert_eq!(PLAIN_CALLS.load(SeqCst), 1);
    }

    static RESULT_CALLS: AtomicU32 = AtomicU32::new(0);

    #[kash(result)]
    fn result(n: u32) -> Result<u32, String> {
        RESULT_CALLS.fetch_add(1, SeqCst);
        std::thread::sleep(SLOW);
        Ok(n)
    }

    #[test]
    fn result_runs_once() {
        at_once(|| assert_eq!(result(1), Ok(1)));
        assert_eq!(RESULT_CALLS.load(SeqCst), 1);
    }

    #[kash(result)]
    fn failing(n: u32) -> Result<u32, String> {
        std::thread::sleep(SLOW);
        Err(format!("{n} is down"))
    }

    /// An error isn't cached, nor shared: every caller gets one of its own
    #[test]
    fn a_failing_result_fails_every_caller() {
        at_once(|| assert_eq!(failing(1), Err("1 is down".to_string())));
        assert_eq!(FAILING.entry_count(), 0);
    }

    static OPTION_CALLS: AtomicU32 = AtomicU32::new(0);

    #[kash(option)]
    fn option(n: u32) -> Option<u32> {
        OPTION_CALLS.fetch_add(1, SeqCst);
        std::thread::sleep(SLOW);
        Some(n)
    }

    #[test]
    fn option_runs_once() {
        at_once(|| assert_eq!(option(1), Some(1)));
        assert_eq!(OPTION_CALLS.load(SeqCst), 1);
    }

    #[cfg(feature = "async")]
    mod async_fns {
        use super::{CALLERS, SLOW};
        use kash::kash;
        use std::sync::atomic::{AtomicU32, Ordering::SeqCst};

        /// Runs `CALLERS` tasks of `f` at once, and returns their outputs
        async fn at_once<F: Future<Output: Send + 'static> + Send + 'static>(
            f: fn() -> F,
        ) -> Vec<F::Output> {
            let tasks: Vec<_> = (0..CALLERS).map(|_| tokio::spawn(f())).collect();
            let mut outputs = Vec::new();
            for task in tasks {
                outputs.push(task.await.unwrap());
            }
            outputs
        }

        static PLAIN_CALLS: AtomicU32 = AtomicU32::new(0);

        #[kash]
        async fn plain(n: u32) -> u32 {
            PLAIN_CALLS.fetch_add(1, SeqCst);
            tokio::time::sleep(SLOW).await;
            n
        }

        #[tokio::test(flavor = "multi_thread")]
        async fn plain_runs_once() {
            assert!(at_once(|| plain(1)).await.iter().all(|n| *n == 1));
            assert_eq!(PLAIN_CALLS.load(SeqCst), 1);
        }

        static RESULT_CALLS: AtomicU32 = AtomicU32::new(0);

        #[kash(result)]
        async fn result(n: u32) -> Result<u32, String> {
            RESULT_CALLS.fetch_add(1, SeqCst);
            tokio::time::sleep(SLOW).await;
            Ok(n)
        }

        #[tokio::test(flavor = "multi_thread")]
        async fn result_runs_once() {
            assert!(at_once(|| result(1)).await.iter().all(|n| *n == Ok(1)));
            assert_eq!(RESULT_CALLS.load(SeqCst), 1);
        }

        #[kash(result)]
        async fn failing(n: u32) -> Result<u32, String> {
            tokio::time::sleep(SLOW).await;
            Err(format!("{n} is down"))
        }

        #[tokio::test(flavor = "multi_thread")]
        async fn a_failing_result_fails_every_caller() {
            let outputs = at_once(|| failing(1)).await;
            assert!(outputs.iter().all(|n| *n == Err("1 is down".to_string())));
            assert_eq!(FAILING.entry_count(), 0);
        }

        static OPTION_CALLS: AtomicU32 = AtomicU32::new(0);

        #[kash(option)]
        async fn option(n: u32) -> Option<u32> {
            OPTION_CALLS.fetch_add(1, SeqCst);
            tokio::time::sleep(SLOW).await;
            Some(n)
        }

        #[tokio::test(flavor = "multi_thread")]
        async fn option_runs_once() {
            assert!(at_once(|| option(1)).await.iter().all(|n| *n == Some(1)));
            assert_eq!(OPTION_CALLS.load(SeqCst), 1);
        }
    }
}
