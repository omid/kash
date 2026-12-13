#![allow(clippy::expect_used)]
use crate::IOKash;
use directories::BaseDirs;
use redb::{
    Database, Durability, ReadableDatabase, ReadableTable, StorageError, Table, TableDefinition,
};
use serde::Serialize;
use serde::de::DeserializeOwned;
use std::marker::PhantomData;
use std::path::Path;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::sync::{Arc, Mutex, PoisonError, Weak};
use std::thread::{self, JoinHandle};
use std::time::{Duration, SystemTime};
use thiserror::Error;

pub struct DiskCacheBuilder<K, V> {
    seconds: Option<u64>,
    sync_to_disk_on_cache_change: bool,
    flush_every_ms: Option<u64>,
    dir: Option<PathBuf>,
    cache_name: String,
    connection_config: Option<redb::Builder>,
    _phantom: PhantomData<(K, V)>,
}

#[derive(Error, Debug)]
pub enum DiskCacheBuildError {
    #[error("Storage connection error")]
    ConnectionError(#[from] redb::Error),
}

static DISK_FILE_PREFIX: &str = "kash_disk_cache";
// 2 is a redb file; 1 was a sled directory
const DISK_FILE_VERSION: u64 = 2;
const TABLE: TableDefinition<'_, &str, &[u8]> = TableDefinition::new("kash");

type KashTable<'txn> = Table<'txn, &'static str, &'static [u8]>;

impl<K, V> DiskCacheBuilder<K, V>
where
    K: ToString,
    V: Serialize + DeserializeOwned,
{
    /// Initialize a `DiskCacheBuilder`
    #[must_use]
    pub fn new(cache_name: &str) -> Self {
        Self {
            seconds: None,
            sync_to_disk_on_cache_change: false,
            flush_every_ms: Some(500),
            dir: None,
            cache_name: cache_name.to_string(),
            connection_config: None,
            _phantom: Default::default(),
        }
    }

    /// Specify the cache ttl in seconds
    #[must_use]
    pub fn set_ttl(mut self, seconds: u64) -> Self {
        self.seconds = Some(seconds);
        self
    }

    /// Set the disk path for where the data will be stored
    #[must_use]
    pub fn set_disk_directory<P: AsRef<Path>>(mut self, dir: P) -> Self {
        self.dir = Some(dir.as_ref().into());
        self
    }

    /// Specify whether each cache change is written to disk at once, which makes every change
    /// wait for the disk. Otherwise, see [`DiskCacheBuilder::set_flush_every_ms`].
    #[must_use]
    pub fn set_sync_to_disk_on_cache_change(mut self, sync_to_disk_on_cache_change: bool) -> Self {
        self.sync_to_disk_on_cache_change = sync_to_disk_on_cache_change;
        self
    }

    /// Specify how often, in milliseconds, a background thread writes cache changes to disk.
    /// Default `Some(500)`.
    ///
    /// The changes in between are written when the cache is dropped too. So a crash, or the exit
    /// of a process that never drops the cache (like the static of a `#[kash(disk)]` function),
    /// loses the changes of up to this long.
    ///
    /// With `None`, there's no thread, and changes are only written when the cache is dropped, or
    /// with [`DiskCacheBuilder::set_sync_to_disk_on_cache_change`].
    #[must_use]
    pub fn set_flush_every_ms(mut self, flush_every_ms: Option<u64>) -> Self {
        self.flush_every_ms = flush_every_ms;
        self
    }

    /// Specify the [`redb::Builder`] that opens the disk cache, e.g. to set the size of its
    /// in-memory cache.
    ///
    /// ```rust
    /// use kash::stores::{DiskCacheBuilder, DiskCache};
    ///
    /// let mut config = redb::Builder::new();
    /// config.set_cache_size(16 * 1024 * 1024);
    /// let cache: DiskCache<String, String> = DiskCacheBuilder::new("my-cache")
    ///     .set_connection_config(config)
    ///     .build()
    ///     .unwrap();
    /// ```
    #[must_use]
    pub fn set_connection_config(mut self, config: redb::Builder) -> Self {
        self.connection_config = Some(config);
        self
    }

    fn default_disk_dir() -> PathBuf {
        BaseDirs::new().map_or_else(
            // a relative path, if even the current directory is gone: opening the cache fails then
            || std::env::current_dir().unwrap_or_default(),
            |base_dirs| {
                let exe_name = std::env::current_exe()
                    .ok()
                    .and_then(|path| {
                        path.file_name()
                            .and_then(|os_str| os_str.to_str().map(|s| format!("{s}_")))
                    })
                    .unwrap_or_default();
                let dir_prefix = format!("{exe_name}{DISK_FILE_PREFIX}");
                base_dirs.cache_dir().join(dir_prefix)
            },
        )
    }

    pub fn build(self) -> Result<DiskCache<K, V>, DiskCacheBuildError> {
        let dir = self.dir.unwrap_or_else(|| Self::default_disk_dir());
        let path = dir.join(format!("{}_v{}", self.cache_name, DISK_FILE_VERSION));
        let config = self.connection_config.unwrap_or_else(redb::Builder::new);
        let connection = open(&dir, &path, &config)?;

        Ok(DiskCache {
            seconds: self.seconds,
            sync_to_disk_on_cache_change: self.sync_to_disk_on_cache_change,
            flush_every: self.flush_every_ms.map(Duration::from_millis),
            path,
            flusher: Mutex::new(None),
            connection: Arc::new(connection),
            pending: Arc::default(),
            _phantom: self._phantom,
        })
    }
}

/// Opens the database, and creates its directory and table if they're missing
fn open(dir: &Path, path: &Path, config: &redb::Builder) -> Result<Database, redb::Error> {
    std::fs::create_dir_all(dir)?;
    let db = config.create(path)?;
    let tx = db.begin_write()?;
    tx.open_table(TABLE)?;
    tx.commit()?;
    Ok(db)
}

/// Cache store backed by disk
pub struct DiskCache<K, V> {
    pub(super) seconds: Option<u64>,
    sync_to_disk_on_cache_change: bool,
    flush_every: Option<Duration>,
    #[allow(unused)]
    path: PathBuf,
    /// Started by the first change; declared before `connection`, so it's stopped before the
    /// database closes
    flusher: Mutex<Option<Flusher>>,
    connection: Arc<Database>,
    /// Whether changes are waiting for the flusher
    pending: Arc<AtomicBool>,
    _phantom: PhantomData<(K, V)>,
}

/// A thread that writes pending changes to disk every `every`, until it's dropped
struct Flusher {
    stop: Option<mpsc::Sender<()>>,
    thread: Option<JoinHandle<()>>,
}

impl Flusher {
    fn start(
        db: Weak<Database>,
        pending: Arc<AtomicBool>,
        every: Duration,
    ) -> std::io::Result<Self> {
        let (stop, stopped) = mpsc::channel::<()>();
        let thread = thread::Builder::new()
            .name("kash-disk-flush".into())
            .spawn(move || {
                while let Err(RecvTimeoutError::Timeout) = stopped.recv_timeout(every) {
                    if pending.swap(false, Ordering::AcqRel) {
                        let flushed = db.upgrade().is_some_and(|db| flush(&db).is_ok());
                        // on an error, try again on the next tick; dropping the cache writes them too
                        pending.fetch_or(!flushed, Ordering::AcqRel);
                    }
                }
            })?;
        Ok(Self {
            stop: Some(stop),
            thread: Some(thread),
        })
    }
}

impl Drop for Flusher {
    fn drop(&mut self) {
        drop(self.stop.take());
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

/// Writes all changes so far to disk, as a commit with the default, immediate durability does
fn flush(db: &Database) -> Result<(), redb::Error> {
    Ok(db.begin_write()?.commit()?)
}

impl<K, V> DiskCache<K, V>
where
    K: ToString,
    V: Serialize + DeserializeOwned,
{
    #[allow(clippy::new_ret_no_self)]
    #[must_use]
    /// Initialize a `DiskCacheBuilder`
    pub fn new(cache_name: &str) -> DiskCacheBuilder<K, V> {
        DiskCacheBuilder::new(cache_name)
    }

    pub fn remove_expired_entries(&self) -> Result<(), DiskCacheError> {
        let now = SystemTime::now();
        Ok(self.write(|table| {
            table.retain(|_, data| live_value::<V>(self.seconds, now, data).is_some())
        })?)
    }

    /// Provide access to the underlying [`Database`]
    #[must_use]
    pub fn connection(&self) -> &Database {
        &self.connection
    }

    /// Provide mutable access to the underlying [`Database`], e.g. to compact it
    pub fn connection_mut(&mut self) -> &mut Database {
        // the flusher's handle on the database rules out `&mut`; the next change restarts it
        *self
            .flusher
            .get_mut()
            .unwrap_or_else(PoisonError::into_inner) = None;
        Arc::get_mut(&mut self.connection).expect("only the disk cache holds its database")
    }

    fn read(&self, key: &str) -> Result<Option<Vec<u8>>, redb::Error> {
        let table = self.connection.begin_read()?.open_table(TABLE)?;
        Ok(table.get(key)?.map(|data| data.value().to_vec()))
    }

    /// Runs `change` in a write transaction, written to disk at once with
    /// [`DiskCacheBuilder::set_sync_to_disk_on_cache_change`], otherwise by the flusher
    fn write<T>(
        &self,
        change: impl FnOnce(&mut KashTable<'_>) -> Result<T, StorageError>,
    ) -> Result<T, redb::Error> {
        let mut tx = self.connection.begin_write()?;
        if !self.sync_to_disk_on_cache_change {
            tx.set_durability(Durability::None)?;
        }
        let result = change(&mut tx.open_table(TABLE)?)?;
        tx.commit()?;
        if !self.sync_to_disk_on_cache_change {
            self.flush_later();
        }
        Ok(result)
    }

    fn flush_later(&self) {
        let Some(every) = self.flush_every else {
            return;
        };
        self.pending.store(true, Ordering::Release);
        let mut flusher = self.flusher.lock().unwrap_or_else(PoisonError::into_inner);
        if flusher.is_none() {
            // if no thread can start, the changes are written when the cache is dropped
            *flusher = Flusher::start(
                Arc::downgrade(&self.connection),
                Arc::clone(&self.pending),
                every,
            )
            .ok();
        }
    }
}

/// The stored value, unless it expired or no longer decodes (e.g. the value type changed)
fn live_value<V: DeserializeOwned>(
    seconds: Option<u64>,
    now: SystemTime,
    data: &[u8],
) -> Option<V> {
    let kash = rmp_serde::from_slice::<KashDiskValue<V>>(data).ok()?;
    let expired = seconds.is_some_and(|ttl| {
        now.duration_since(kash.created_at).unwrap_or_default() >= Duration::from_secs(ttl)
    });
    (!expired).then_some(kash.value)
}

#[derive(Error, Debug)]
pub enum DiskCacheError {
    #[error("Storage error")]
    StorageError(#[from] redb::Error),
    #[error("Error serializing cached value")]
    CacheSerializationError(#[from] rmp_serde::encode::Error),
}

#[derive(serde::Serialize, serde::Deserialize)]
struct KashDiskValue<V> {
    pub(crate) value: V,
    pub(crate) created_at: SystemTime,
}

impl<V> KashDiskValue<V> {
    fn new(value: V) -> Self {
        Self {
            value,
            created_at: SystemTime::now(),
        }
    }
}

impl<K, V> IOKash<K, V> for DiskCache<K, V>
where
    K: ToString,
    V: Serialize + DeserializeOwned,
{
    type Error = DiskCacheError;

    fn get(&self, k: &K) -> Result<Option<V>, DiskCacheError> {
        let key = k.to_string();
        let Some(data) = self.read(&key)? else {
            return Ok(None);
        };
        let value = live_value(self.seconds, SystemTime::now(), &data);
        if value.is_none() {
            // drop the dead value, unless a concurrent `set` replaced it meanwhile
            self.write(|table| {
                if table
                    .get(key.as_str())?
                    .is_some_and(|now| now.value() == data)
                {
                    table.remove(key.as_str())?;
                }
                Ok(())
            })?;
        }
        Ok(value)
    }

    fn set(&self, k: K, v: V) -> Result<Option<V>, DiskCacheError> {
        let key = k.to_string();
        let value = rmp_serde::to_vec(&KashDiskValue::new(v))?;
        let now = SystemTime::now();
        Ok(self.write(|table| {
            let old = table.insert(key.as_str(), value.as_slice())?;
            Ok(old.and_then(|data| live_value(self.seconds, now, data.value())))
        })?)
    }

    fn remove(&self, k: &K) -> Result<Option<V>, DiskCacheError> {
        let key = k.to_string();
        let now = SystemTime::now();
        Ok(self.write(|table| {
            let old = table.remove(key.as_str())?;
            Ok(old.and_then(|data| live_value(self.seconds, now, data.value())))
        })?)
    }

    fn clear(&self) -> Result<(), DiskCacheError> {
        Ok(self.write(|table| table.retain(|_, _| false))?)
    }

    fn ttl(&self) -> Option<u64> {
        self.seconds
    }

    fn set_ttl(&mut self, seconds: u64) -> Option<u64> {
        self.seconds.replace(seconds)
    }

    fn unset_ttl(&mut self) -> Option<u64> {
        self.seconds.take()
    }
}

#[allow(clippy::unwrap_used, non_snake_case)]
#[cfg(test)]
mod test_DiskCache {
    use googletest::{
        assert_that,
        matchers::{anything, eq, none, ok, some},
    };
    use std::thread::sleep;
    use std::time::Duration;
    use tempfile::TempDir;

    use super::*;

    /// If passing `no_exist` to the macro:
    /// This gives you a `TempDir` where the directory does not exist
    /// so you can copy / move things to the returned `TmpDir.path()`
    /// and those files will be removed when the `TempDir` is dropped
    macro_rules! temp_dir {
        () => {
            TempDir::new().expect("Error creating temp dir")
        };
        (no_exist) => {{
            let tmp_dir = TempDir::new().expect("Error creating temp dir");
            std::fs::remove_dir_all(tmp_dir.path()).expect("error emptying the tmp dir");
            tmp_dir
        }};
    }

    fn now_millis() -> u128 {
        SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_millis()
    }

    const TEST_KEY: u32 = 1;
    const TEST_VAL: u32 = 100;
    const TEST_KEY_1: u32 = 2;
    const TEST_VAL_1: u32 = 200;
    const LIFE_SPAN_2_SECS: u64 = 2;
    const LIFE_SPAN_1_SEC: u64 = 1;

    #[googletest::test]
    fn cache_get_after_cache_remove_returns_none() {
        let tmp_dir = temp_dir!();
        let cache = cache_in(&tmp_dir, None);

        let kash = cache.get(&TEST_KEY).unwrap();
        assert_that!(
            kash,
            none(),
            "Getting a non-existent key-value should return None"
        );

        let kash = cache.set(TEST_KEY, TEST_VAL).unwrap();
        assert_that!(kash, none(), "Setting a new key-value should return None");

        let kash = cache.set(TEST_KEY, TEST_VAL_1).unwrap();
        assert_that!(
            kash,
            some(eq(TEST_VAL)),
            "Setting an existing key-value should return the old value"
        );

        let kash = cache.get(&TEST_KEY).unwrap();
        assert_that!(
            kash,
            some(eq(TEST_VAL_1)),
            "Getting an existing key-value should return the value"
        );

        let kash = cache.remove(&TEST_KEY).unwrap();
        assert_that!(
            kash,
            some(eq(TEST_VAL_1)),
            "Removing an existing key-value should return the value"
        );

        let kash = cache.get(&TEST_KEY).unwrap();
        assert_that!(kash, none(), "Getting a removed key should return None");

        drop(cache);
    }

    #[googletest::test]
    fn cache_get_after_cache_clear_returns_none() {
        let tmp_dir = temp_dir!();
        let cache = cache_in(&tmp_dir, None);

        let kash = cache.get(&TEST_KEY).unwrap();
        assert_that!(
            kash,
            none(),
            "Getting a non-existent key-value should return None"
        );

        let kash = cache.set(TEST_KEY, TEST_VAL).unwrap();
        assert_that!(kash, none(), "Setting a new key-value should return None");

        let kash = cache.set(TEST_KEY, TEST_VAL_1).unwrap();
        assert_that!(
            kash,
            some(eq(TEST_VAL)),
            "Setting an existing key-value should return the old value"
        );

        let kash = cache.get(&TEST_KEY).unwrap();
        assert_that!(
            kash,
            some(eq(TEST_VAL_1)),
            "Getting an existing key-value should return the value"
        );

        cache.clear().unwrap();

        let kash = cache.get(&TEST_KEY).unwrap();
        assert_that!(kash, none(), "Getting a cleared key should return None");

        drop(cache);
    }

    #[googletest::test]
    fn values_expire_when_lifespan_elapses_returning_none() {
        let tmp_dir = temp_dir!();
        let cache = cache_in(&tmp_dir, Some(LIFE_SPAN_2_SECS));

        assert_that!(
            cache.get(&TEST_KEY),
            ok(none()),
            "Getting a non-existent key-value should return None"
        );

        assert_that!(
            cache.set(TEST_KEY, 100),
            ok(none()),
            "Setting a new key-value should return None"
        );
        assert_that!(
            cache.get(&TEST_KEY),
            ok(some(anything())),
            "Getting an existing key-value before it expires should return the value"
        );

        // Let the ttl expire
        sleep(Duration::from_secs(LIFE_SPAN_2_SECS));
        sleep(Duration::from_micros(500)); // a bit extra for good measure
        assert_that!(
            cache.get(&TEST_KEY),
            ok(none()),
            "Getting an expired key-value should return None"
        );
    }

    #[googletest::test]
    fn set_lifespan_to_a_different_lifespan_is_respected() {
        // COPY PASTE of [values_expire_when_lifespan_elapses_returning_none]
        let tmp_dir = temp_dir!();
        let mut cache = cache_in(&tmp_dir, Some(LIFE_SPAN_2_SECS));

        assert_that!(
            cache.get(&TEST_KEY),
            ok(none()),
            "Getting a non-existent key-value should return None"
        );

        assert_that!(
            cache.set(TEST_KEY, TEST_VAL),
            ok(none()),
            "Setting a new key-value should return None"
        );

        // Let the ttl expire
        sleep(Duration::from_secs(LIFE_SPAN_2_SECS));
        sleep(Duration::from_micros(500)); // a bit extra for good measure
        assert_that!(
            cache.get(&TEST_KEY),
            ok(none()),
            "Getting an expired key-value should return None"
        );

        let old_from_setting_lifespan = cache
            .set_ttl(LIFE_SPAN_1_SEC)
            .expect("error setting new ttl");
        assert_that!(
            old_from_setting_lifespan,
            eq(LIFE_SPAN_2_SECS),
            "Setting ttl should return the old ttl"
        );
        assert_that!(
            cache.set(TEST_KEY, TEST_VAL),
            ok(none()),
            "Setting a previously expired key-value should return None"
        );
        assert_that!(
            cache.get(&TEST_KEY),
            ok(some(eq(&TEST_VAL))),
            "Getting a new set (previously expired) key-value should return the value"
        );

        // Let the new ttl expire
        sleep(Duration::from_secs(LIFE_SPAN_1_SEC));
        sleep(Duration::from_micros(500)); // a bit extra for good measure
        assert_that!(
            cache.get(&TEST_KEY),
            ok(none()),
            "Getting an expired key-value should return None"
        );

        cache.set_ttl(10).expect("error setting ttl");
        assert_that!(
            cache.set(TEST_KEY, TEST_VAL),
            ok(none()),
            "Setting a previously expired key-value should return None"
        );

        // TODO: Why are we now setting an irrelevant key?
        assert_that!(
            cache.set(TEST_KEY_1, TEST_VAL),
            ok(none()),
            "Setting a new, separate, key-value should return None"
        );

        assert_that!(
            cache.get(&TEST_KEY),
            ok(some(eq(&TEST_VAL))),
            "Getting a new set (previously expired) key-value should return the value"
        );
        assert_that!(
            cache.get(&TEST_KEY),
            ok(some(eq(&TEST_VAL))),
            "Getting the same value again should return the value"
        );
    }

    #[googletest::test]
    // TODO: Consider removing this test, as it's not really testing anything.
    // If we want to check that setting a different disk directory to the default doesn't change anything,
    // we should design the tests to run all the same tests but parameterized with different conditions.
    fn does_not_break_when_constructed_using_default_disk_directory() {
        let cache: DiskCache<u32, u32> =
            DiskCache::new(&format!("{}_disk-cache-test-default-dir", now_millis()))
                // use the default disk directory
                .build()
                .unwrap();

        let kash = cache.get(&TEST_KEY).unwrap();
        assert_that!(
            kash,
            none(),
            "Getting a non-existent key-value should return None"
        );

        let kash = cache.set(TEST_KEY, TEST_VAL).unwrap();
        assert_that!(kash, none(), "Setting a new key-value should return None");

        let kash = cache.set(TEST_KEY, TEST_VAL_1).unwrap();
        assert_that!(
            kash,
            some(eq(TEST_VAL)),
            "Setting an existing key-value should return the old value"
        );

        // remove the cache dir to clean up the test as we're not using a temp dir
        std::fs::remove_file(cache.path).expect("error in clean up removing the cache file");
    }

    fn cache_in(tmp_dir: &TempDir, ttl: Option<u64>) -> DiskCache<u32, u32> {
        let builder = DiskCache::new("test-cache").set_disk_directory(tmp_dir.path());
        match ttl {
            Some(ttl) => builder.set_ttl(ttl),
            None => builder,
        }
        .build()
        .unwrap()
    }

    /// Stores `bytes` as they are, bypassing `set`
    fn insert_raw(cache: &DiskCache<u32, u32>, key: &str, bytes: &[u8]) {
        cache
            .write(|table| table.insert(key, bytes).map(drop))
            .unwrap();
    }

    fn contains(cache: &DiskCache<u32, u32>, key: &str) -> bool {
        cache.read(key).unwrap().is_some()
    }

    /// Writes all changes so far to disk, through the public redb API
    fn flush(cache: &DiskCache<u32, u32>) {
        let tx = cache.connection().begin_write().unwrap();
        tx.commit().expect("error flushing cache");
    }

    /// Stores a value as if it was set long ago, so any ttl has expired
    fn insert_old(cache: &DiskCache<u32, u32>, key: u32, value: u32) {
        let old = KashDiskValue {
            value,
            created_at: std::time::UNIX_EPOCH,
        };
        let bytes = rmp_serde::to_vec(&old).unwrap();
        insert_raw(cache, &key.to_string(), &bytes);
    }

    /// Bytes that are not a `KashDiskValue<u32>`: random garbage, and a valid value of another type
    fn undecodable() -> [Vec<u8>; 2] {
        [
            b"garbage".to_vec(),
            rmp_serde::to_vec(&KashDiskValue::new("a string".to_string())).unwrap(),
        ]
    }

    #[googletest::test]
    fn undecodable_values_are_a_cache_miss() {
        for ttl in [None, Some(60)] {
            for bytes in undecodable() {
                let tmp_dir = temp_dir!();
                let cache = cache_in(&tmp_dir, ttl);
                let key = TEST_KEY.to_string();

                insert_raw(&cache, &key, &bytes);
                assert_that!(cache.get(&TEST_KEY), ok(none()), "get, ttl {ttl:?}");
                assert_that!(contains(&cache, &key), eq(false));

                insert_raw(&cache, &key, &bytes);
                assert_that!(
                    cache.set(TEST_KEY, TEST_VAL),
                    ok(none()),
                    "set, ttl {ttl:?}"
                );
                assert_that!(cache.get(&TEST_KEY), ok(some(eq(&TEST_VAL))));

                insert_raw(&cache, &key, &bytes);
                assert_that!(cache.remove(&TEST_KEY), ok(none()), "remove, ttl {ttl:?}");
                assert_that!(contains(&cache, &key), eq(false));
            }
        }
    }

    #[googletest::test]
    fn expired_values_are_not_returned_by_set_or_remove() {
        let tmp_dir = temp_dir!();
        let cache = cache_in(&tmp_dir, Some(LIFE_SPAN_1_SEC));
        insert_old(&cache, TEST_KEY, TEST_VAL);
        insert_old(&cache, TEST_KEY_1, TEST_VAL_1);

        assert_that!(cache.set(TEST_KEY, TEST_VAL_1), ok(none()));
        assert_that!(cache.get(&TEST_KEY), ok(some(eq(&TEST_VAL_1))));
        assert_that!(cache.remove(&TEST_KEY_1), ok(none()));
        assert_that!(cache.get(&TEST_KEY_1), ok(none()));
    }

    #[googletest::test]
    fn unset_ttl_keeps_values_forever() {
        let tmp_dir = temp_dir!();
        let mut cache = cache_in(&tmp_dir, Some(LIFE_SPAN_1_SEC));
        assert_that!(cache.ttl(), some(eq(LIFE_SPAN_1_SEC)));
        assert_that!(cache.unset_ttl(), some(eq(LIFE_SPAN_1_SEC)));
        assert_that!(cache.ttl(), none());
        assert_that!(cache.unset_ttl(), none());
        assert_that!(cache.set_ttl(LIFE_SPAN_2_SECS), none());

        cache.unset_ttl();
        insert_old(&cache, TEST_KEY, TEST_VAL);
        assert_that!(cache.get(&TEST_KEY), ok(some(eq(&TEST_VAL))));
        assert_that!(cache.set(TEST_KEY, TEST_VAL_1), ok(some(eq(&TEST_VAL))));
    }

    #[googletest::test]
    fn ttl_applies_to_values_stored_before_it_was_set() {
        let tmp_dir = temp_dir!();
        let mut cache = cache_in(&tmp_dir, None);
        insert_old(&cache, TEST_KEY, TEST_VAL);
        assert_that!(cache.get(&TEST_KEY), ok(some(eq(&TEST_VAL))));
        cache.set_ttl(LIFE_SPAN_1_SEC);
        assert_that!(cache.get(&TEST_KEY), ok(none()));
    }

    #[googletest::test]
    fn remove_expired_entries_only_removes_expired_ones() {
        for sync in [false, true] {
            let tmp_dir = temp_dir!();
            let cache: DiskCache<u32, u32> = DiskCache::new("test-cache")
                .set_disk_directory(tmp_dir.path())
                .set_ttl(LIFE_SPAN_1_SEC)
                .set_sync_to_disk_on_cache_change(sync)
                .build()
                .unwrap();
            insert_old(&cache, TEST_KEY, TEST_VAL);
            cache.set(TEST_KEY_1, TEST_VAL_1).unwrap();

            cache.remove_expired_entries().unwrap();

            assert_that!(contains(&cache, &TEST_KEY.to_string()), eq(false));
            assert_that!(contains(&cache, &TEST_KEY_1.to_string()), eq(true));
            assert_that!(cache.get(&TEST_KEY_1), ok(some(eq(&TEST_VAL_1))));
        }
    }

    #[googletest::test]
    fn remove_expired_entries_without_ttl_only_removes_undecodable_ones() {
        let tmp_dir = temp_dir!();
        let cache = cache_in(&tmp_dir, None);
        cache.set(TEST_KEY, TEST_VAL).unwrap();
        for bytes in undecodable() {
            insert_raw(&cache, "bad", &bytes);
            cache.remove_expired_entries().unwrap();
            assert_that!(contains(&cache, "bad"), eq(false));
        }
        assert_that!(cache.get(&TEST_KEY), ok(some(eq(&TEST_VAL))));
    }

    #[googletest::test]
    fn zero_ttl_expires_immediately() {
        let tmp_dir = temp_dir!();
        let cache = cache_in(&tmp_dir, Some(0));
        assert_that!(cache.set(TEST_KEY, TEST_VAL), ok(none()));
        assert_that!(cache.get(&TEST_KEY), ok(none()));
    }

    #[googletest::test]
    fn values_survive_reopening_the_cache() {
        let tmp_dir = temp_dir!();
        let cache = cache_in(&tmp_dir, None);
        cache.set(TEST_KEY, TEST_VAL).unwrap();
        flush(&cache);
        drop(cache);

        let cache = cache_in(&tmp_dir, None);
        assert_that!(cache.get(&TEST_KEY), ok(some(eq(&TEST_VAL))));
    }

    #[googletest::test]
    fn pending_changes_are_written_to_disk_when_the_cache_is_dropped() {
        let tmp_dir = temp_dir!();
        let cache = cache_in(&tmp_dir, None);
        cache.set(TEST_KEY, TEST_VAL).unwrap();
        cache.set(TEST_KEY_1, TEST_VAL_1).unwrap();
        drop(cache);

        let cache = cache_in(&tmp_dir, None);
        assert_that!(cache.get(&TEST_KEY), ok(some(eq(&TEST_VAL))));
        assert_that!(cache.get(&TEST_KEY_1), ok(some(eq(&TEST_VAL_1))));
    }

    #[googletest::test]
    fn connection_config_and_the_connection_are_used() {
        let tmp_dir = temp_dir!();
        let mut config = redb::Builder::new();
        config.set_cache_size(1 << 20);
        let mut cache: DiskCache<u32, u32> = DiskCache::new("test-cache")
            .set_disk_directory(tmp_dir.path())
            .set_connection_config(config)
            .build()
            .unwrap();
        cache.set(TEST_KEY, TEST_VAL).unwrap();

        let table = cache.connection().begin_read().unwrap().open_table(TABLE);
        assert_that!(
            redb::ReadableTableMetadata::len(&table.unwrap()),
            ok(eq(&1))
        );
        assert_that!(
            cache
                .connection_mut()
                .compact(redb::CompactionMode::Balanced),
            ok(anything())
        );
        assert_that!(cache.get(&TEST_KEY), ok(some(eq(&TEST_VAL))));
    }

    #[googletest::test]
    fn build_fails_when_the_directory_is_a_file() {
        let tmp_dir = temp_dir!();
        let file = tmp_dir.path().join("a-file");
        std::fs::write(&file, b"").unwrap();
        let res: Result<DiskCache<u32, u32>, _> = DiskCache::new("test-cache")
            .set_disk_directory(&file)
            .build();
        assert!(matches!(res, Err(DiskCacheBuildError::ConnectionError(_))));
    }

    mod set_sync_to_disk_on_cache_change {

        mod when_no_auto_flushing {
            use super::super::*;

            fn check_on_recovered_cache(
                set_sync_to_disk_on_cache_change: bool,
                run_on_original_cache: fn(&DiskCache<u32, u32>) -> (),
                run_on_recovered_cache: fn(&DiskCache<u32, u32>) -> (),
            ) {
                const CACHE_NAME: &str = "test-cache";
                let original_cache_tmp_dir = temp_dir!();
                let copied_cache_tmp_dir = temp_dir!(no_exist);

                let cache: DiskCache<u32, u32> = DiskCache::new(CACHE_NAME)
                    .set_disk_directory(original_cache_tmp_dir.path())
                    .set_sync_to_disk_on_cache_change(set_sync_to_disk_on_cache_change) // WHAT'S BEING TESTED
                    // NOTE: disabling automatic flushing, so that we only test the flushing of cache_set
                    .set_flush_every_ms(None)
                    .build()
                    .unwrap();

                // flush the cache to disk before any cache setting, so that when we create the recovered cache
                // it has something to recover from, even if set_cache doesn't write to disk as we'd like.
                flush(&cache);

                run_on_original_cache(&cache);

                // freeze the current state of the cache files by copying them to a new location
                // we do this before dropping the cache, as dropping the cache seems to flush to the disk
                let recovered_cache = clone_cache_to_new_location_no_flushing(
                    CACHE_NAME,
                    &cache,
                    copied_cache_tmp_dir.path(),
                );

                run_on_recovered_cache(&recovered_cache);
            }

            mod changes_persist_after_recovery_when_set_to_true {
                use super::*;

                #[googletest::test]
                #[cfg_attr(windows, ignore = "Windows locks the file of an open cache")]
                fn for_cache_set() {
                    check_on_recovered_cache(
                        false,
                        |cache| {
                            // write to the cache, we expect this to persist if the connection is flushed on cache_set
                            cache
                                .set(TEST_KEY, TEST_VAL)
                                .expect("error setting cache in assemble stage");
                        },
                        |recovered_cache| {
                            assert_that!(
                                recovered_cache.get(&TEST_KEY),
                                ok(none()),
                                "set_sync_to_disk_on_cache_change is false, and there is no auto-flushing, so the cache should not have persisted"
                            );
                        },
                    );
                }

                #[googletest::test]
                #[cfg_attr(windows, ignore = "Windows locks the file of an open cache")]
                fn for_cache_remove() {
                    check_on_recovered_cache(
                        false,
                        |cache| {
                            // write to the cache, we expect this to persist if the connection is flushed on cache_set
                            cache
                                .set(TEST_KEY, TEST_VAL)
                                .expect("error setting cache in assemble stage");

                            // manually flush the cache so that we only test cache_remove
                            flush(cache);

                            cache
                                .remove(&TEST_KEY)
                                .expect("error removing cache in assemble stage");
                        },
                        |recovered_cache| {
                            assert_that!(
                                recovered_cache.get(&TEST_KEY),
                                ok(some(eq(&TEST_VAL))),
                                "set_sync_to_disk_on_cache_change is false, and there is no auto-flushing, so the cache_remove should not have persisted"
                            );
                        },
                    );
                }

                #[googletest::test]
                #[cfg_attr(windows, ignore = "Windows locks the file of an open cache")]
                fn for_cache_clear() {
                    check_on_recovered_cache(
                        false,
                        |cache| {
                            // write to the cache, we expect this to persist if the connection is cleared on cache_set
                            cache
                                .set(TEST_KEY, TEST_VAL)
                                .expect("error setting cache in assemble stage");

                            // manually flush the cache so that we only test cache_clear
                            flush(cache);

                            cache
                                .clear()
                                .expect("error clearing cache in assemble stage");
                        },
                        |recovered_cache| {
                            assert_that!(
                                recovered_cache.get(&TEST_KEY),
                                ok(some(eq(&TEST_VAL))),
                                "set_sync_to_disk_on_cache_change is false, and there is no auto-flushing, so the cache_clear should not have persisted"
                            );
                        },
                    );
                }
            }

            /// This is the anti-test
            mod changes_do_not_persist_after_recovery_when_set_to_false {
                use super::*;

                #[googletest::test]
                #[cfg_attr(windows, ignore = "Windows locks the file of an open cache")]
                fn for_cache_set() {
                    check_on_recovered_cache(
                        true,
                        |cache| {
                            // write to the cache, we expect this to persist if the connection is flushed on cache_set
                            cache
                                .set(TEST_KEY, TEST_VAL)
                                .expect("error setting cache in assemble stage");
                        },
                        |recovered_cache| {
                            assert_that!(
                                recovered_cache.get(&TEST_KEY),
                                ok(some(eq(&TEST_VAL))),
                                "Getting a set key should return the value"
                            );
                        },
                    );
                }

                #[googletest::test]
                #[cfg_attr(windows, ignore = "Windows locks the file of an open cache")]
                fn for_cache_remove() {
                    check_on_recovered_cache(
                        true,
                        |cache| {
                            // write to the cache, we expect this to persist if the connection is flushed on cache_set
                            cache
                                .set(TEST_KEY, TEST_VAL)
                                .expect("error setting cache in assemble stage");

                            cache
                                .remove(&TEST_KEY)
                                .expect("error removing cache in assemble stage");
                        },
                        |recovered_cache| {
                            assert_that!(
                                recovered_cache.get(&TEST_KEY),
                                ok(none()),
                                "Getting a removed key should return None"
                            );
                        },
                    );
                }

                #[googletest::test]
                #[cfg_attr(windows, ignore = "Windows locks the file of an open cache")]
                fn for_cache_clear() {
                    check_on_recovered_cache(
                        true,
                        |cache| {
                            // write to the cache, we expect this to persist if the connection is cleared on cache_set
                            cache
                                .set(TEST_KEY, TEST_VAL)
                                .expect("error setting cache in assemble stage");

                            cache
                                .clear()
                                .expect("error clearing cache in assemble stage");
                        },
                        |recovered_cache| {
                            assert_that!(
                                recovered_cache.get(&TEST_KEY),
                                ok(none()),
                                "Getting a cleared key should return None"
                            );
                        },
                    );
                }
            }

            pub(super) fn clone_cache_to_new_location_no_flushing(
                cache_name: &str,
                cache: &DiskCache<u32, u32>,
                new_location: &Path,
            ) -> DiskCache<u32, u32> {
                std::fs::create_dir_all(new_location).unwrap();
                std::fs::copy(
                    &cache.path,
                    new_location.join(cache.path.file_name().unwrap()),
                )
                .expect("error copying the cache file");

                DiskCache::new(cache_name)
                    .set_disk_directory(new_location)
                    .build()
                    .expect("error building cache from copied files")
            }
        }

        mod with_auto_flushing {
            use super::super::*;
            use super::when_no_auto_flushing::clone_cache_to_new_location_no_flushing;

            const CACHE_NAME: &str = "test-cache";

            fn cache_flushing_every(
                tmp_dir: &TempDir,
                flush_every_ms: Option<u64>,
            ) -> DiskCache<u32, u32> {
                DiskCache::new(CACHE_NAME)
                    .set_disk_directory(tmp_dir.path())
                    .set_flush_every_ms(flush_every_ms)
                    .build()
                    .unwrap()
            }

            /// `TEST_KEY`'s value in a copy of the cache's file, as a crash would leave it
            fn on_disk(cache: &DiskCache<u32, u32>) -> Option<u32> {
                let copied_cache_tmp_dir = temp_dir!(no_exist);
                clone_cache_to_new_location_no_flushing(
                    CACHE_NAME,
                    cache,
                    copied_cache_tmp_dir.path(),
                )
                .get(&TEST_KEY)
                .unwrap()
            }

            /// `TEST_KEY`'s value on disk, once the flusher wrote `expected`, or after 5s
            fn on_disk_eventually(
                cache: &DiskCache<u32, u32>,
                expected: Option<u32>,
            ) -> Option<u32> {
                for _ in 0..500 {
                    if on_disk(cache) == expected {
                        break;
                    }
                    sleep(Duration::from_millis(10));
                }
                on_disk(cache)
            }

            #[googletest::test]
            #[cfg_attr(windows, ignore = "Windows locks the file of an open cache")]
            fn changes_wait_for_the_flusher() {
                let tmp_dir = temp_dir!();
                let cache = cache_flushing_every(&tmp_dir, Some(3_600_000));
                cache.set(TEST_KEY, TEST_VAL).unwrap();
                assert_that!(on_disk(&cache), none());
            }

            #[googletest::test]
            #[cfg_attr(windows, ignore = "Windows locks the file of an open cache")]
            fn the_flusher_writes_changes_without_another_change() {
                let tmp_dir = temp_dir!();
                let cache = cache_flushing_every(&tmp_dir, Some(20));
                cache.set(TEST_KEY, TEST_VAL).unwrap();
                assert_that!(
                    on_disk_eventually(&cache, Some(TEST_VAL)),
                    some(eq(TEST_VAL))
                );

                cache.remove(&TEST_KEY).unwrap();
                assert_that!(on_disk_eventually(&cache, None), none());
            }

            #[googletest::test]
            #[cfg_attr(windows, ignore = "Windows locks the file of an open cache")]
            fn the_next_change_restarts_the_flusher_after_connection_mut() {
                let tmp_dir = temp_dir!();
                let mut cache = cache_flushing_every(&tmp_dir, Some(20));
                cache.set(TEST_KEY_1, TEST_VAL_1).unwrap();
                cache.connection_mut();
                cache.set(TEST_KEY, TEST_VAL).unwrap();
                assert_that!(
                    on_disk_eventually(&cache, Some(TEST_VAL)),
                    some(eq(TEST_VAL))
                );
            }

            #[googletest::test]
            #[cfg_attr(windows, ignore = "Windows locks the file of an open cache")]
            fn none_never_writes_changes() {
                let tmp_dir = temp_dir!();
                let cache = cache_flushing_every(&tmp_dir, None);
                cache.set(TEST_KEY, TEST_VAL).unwrap();
                sleep(Duration::from_millis(600));
                assert_that!(on_disk(&cache), none());
            }

            #[googletest::test]
            fn defaults_to_500ms() {
                let tmp_dir = temp_dir!();
                let cache: DiskCache<u32, u32> = DiskCache::new(CACHE_NAME)
                    .set_disk_directory(tmp_dir.path())
                    .build()
                    .unwrap();
                assert_that!(cache.flush_every, some(eq(Duration::from_millis(500))));
            }
        }
    }
}
