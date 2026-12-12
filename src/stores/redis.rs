use crate::IOKash;
use redis::Pipeline;
use serde::Serialize;
use serde::de::DeserializeOwned;
use std::fmt::Display;
use std::marker::PhantomData;
use thiserror::Error;

pub struct RedisCacheBuilder<K, V> {
    seconds: Option<u64>,
    namespace: Option<String>,
    prefix: String,
    connection_string: Option<String>,
    pool_max_size: Option<u32>,
    pool_min_idle: Option<u32>,
    pool_max_lifetime: Option<std::time::Duration>,
    pool_idle_timeout: Option<std::time::Duration>,
    _phantom: PhantomData<(K, V)>,
}

const ENV_KEY: &str = "KASH_REDIS_CONNECTION_STRING";
const DEFAULT_NAMESPACE: &str = "kash:";

#[derive(Error, Debug)]
pub enum RedisCacheBuildError {
    #[error("redis connection error")]
    Connection(#[from] redis::RedisError),
    #[error("redis pool error")]
    Pool(#[from] r2d2::Error),
    #[error("Connection string not specified or invalid in env var {env_key:?}: {error:?}")]
    MissingConnectionString {
        env_key: String,
        error: std::env::VarError,
    },
}

impl<K, V> RedisCacheBuilder<K, V>
where
    K: Display,
    V: Serialize + DeserializeOwned,
{
    /// Initialize a `RedisCacheBuilder`
    #[must_use]
    pub fn new(prefix: &str, seconds: Option<u64>) -> RedisCacheBuilder<K, V> {
        Self {
            seconds,
            namespace: None,
            prefix: prefix.to_string(),
            connection_string: None,
            pool_max_size: None,
            pool_min_idle: None,
            pool_max_lifetime: None,
            pool_idle_timeout: None,
            _phantom: PhantomData,
        }
    }

    /// Specify the cache ttl in seconds
    #[must_use]
    pub fn set_ttl(mut self, seconds: u64) -> Self {
        self.seconds = Some(seconds);
        self
    }

    /// Set the namespace for cache keys. Defaults to `kash:`.
    /// Used to generate keys formatted as: `{namespace}{prefix}{key}`
    /// Note that no delimiters are implicitly added, so you may pass
    /// an empty string if you want there to be no namespace on keys.
    #[must_use]
    pub fn set_namespace(mut self, namespace: &str) -> Self {
        self.namespace = Some(namespace.to_string());
        self
    }

    /// Set the prefix for cache keys.
    /// Used to generate keys formatted as: `{namespace}{prefix}{key}`
    /// Note that no delimiters are implicitly added, so you may pass
    /// an empty string if you want there to be no prefix on keys.
    #[must_use]
    pub fn set_prefix(mut self, prefix: &str) -> Self {
        self.prefix = prefix.to_string();
        self
    }

    /// Set the connection string for redis
    #[must_use]
    pub fn set_connection_string(mut self, cs: &str) -> Self {
        self.connection_string = Some(cs.to_string());
        self
    }

    /// Set the max size of the underlying redis connection pool
    #[must_use]
    pub fn set_connection_pool_max_size(mut self, max_size: u32) -> Self {
        self.pool_max_size = Some(max_size);
        self
    }

    /// Set the minimum number of idle redis connections that should be maintained by the
    /// underlying redis connection pool
    #[must_use]
    pub fn set_connection_pool_min_idle(mut self, min_idle: u32) -> Self {
        self.pool_min_idle = Some(min_idle);
        self
    }

    /// Set the max lifetime of connections used by the underlying redis connection pool
    #[must_use]
    pub fn set_connection_pool_max_lifetime(mut self, max_lifetime: std::time::Duration) -> Self {
        self.pool_max_lifetime = Some(max_lifetime);
        self
    }

    /// Set the max lifetime of idle connections maintained by the underlying redis connection pool
    #[must_use]
    pub fn set_connection_pool_idle_timeout(mut self, idle_timeout: std::time::Duration) -> Self {
        self.pool_idle_timeout = Some(idle_timeout);
        self
    }

    /// Return the current connection string or load from the env var: `KASH_REDIS_CONNECTION_STRING`
    ///
    /// # Errors
    ///
    /// Will return `RedisCacheBuildError::MissingConnectionString` if connection string is not set
    pub fn connection_string(&self) -> Result<String, RedisCacheBuildError> {
        resolve_connection_string(self.connection_string.as_ref())
    }

    fn create_pool(&self, cs: &str) -> Result<r2d2::Pool<redis::Client>, RedisCacheBuildError> {
        // only override what was set, as the pool builder starts from non-`None` defaults
        let mut pool_builder = r2d2::Pool::builder();
        if let Some(max_size) = self.pool_max_size {
            pool_builder = pool_builder.max_size(max_size);
        }
        if let Some(min_idle) = self.pool_min_idle {
            pool_builder = pool_builder.min_idle(Some(min_idle));
        }
        if let Some(max_lifetime) = self.pool_max_lifetime {
            pool_builder = pool_builder.max_lifetime(Some(max_lifetime));
        }
        if let Some(idle_timeout) = self.pool_idle_timeout {
            pool_builder = pool_builder.idle_timeout(Some(idle_timeout));
        }
        Ok(pool_builder.build(redis::Client::open(cs)?)?)
    }

    /// The last step in building a `RedisCache` is to call `build()`
    ///
    /// # Errors
    ///
    /// Will return a `RedisCacheBuildError`, depending on the error
    pub fn build(self) -> Result<RedisCache<K, V>, RedisCacheBuildError> {
        let connection_string = self.connection_string()?;
        Ok(RedisCache {
            seconds: self.seconds,
            pool: self.create_pool(&connection_string)?,
            combined_prefix: combined_prefix(self.namespace.as_deref(), &self.prefix),
            connection_string,
            _phantom: PhantomData,
        })
    }
}

/// Cache store backed by redis
///
/// Values have a ttl applied and enforced by redis.
/// Uses an r2d2 connection pool under the hood.
pub struct RedisCache<K, V> {
    pub(super) seconds: Option<u64>,
    combined_prefix: String,
    connection_string: String,
    pool: r2d2::Pool<redis::Client>,
    _phantom: PhantomData<(K, V)>,
}

impl<K, V> RedisCache<K, V>
where
    K: Display,
    V: Serialize + DeserializeOwned,
{
    #[allow(clippy::new_ret_no_self)]
    /// Initialize a `RedisCacheBuilder`
    #[must_use]
    pub fn new(prefix: &str, seconds: Option<u64>) -> RedisCacheBuilder<K, V> {
        RedisCacheBuilder::new(prefix, seconds)
    }

    fn generate_key(&self, key: impl Display) -> String {
        format!("{}{key}", self.combined_prefix)
    }

    /// Return the redis connection string used
    #[must_use]
    pub fn connection_string(&self) -> &str {
        &self.connection_string
    }
}

#[derive(Error, Debug)]
pub enum RedisCacheError {
    #[error("redis error")]
    RedisCacheError(#[from] redis::RedisError),
    #[error("redis pool error")]
    PoolError(#[from] r2d2::Error),
    #[error("Error serializing cached value")]
    CacheSerializationError(#[from] rmp_serde::encode::Error),
}

impl<K, V> IOKash<K, V> for RedisCache<K, V>
where
    K: Display,
    V: Serialize + DeserializeOwned,
{
    type Error = RedisCacheError;

    fn get(&self, k: &K) -> Result<Option<V>, RedisCacheError> {
        let mut conn = self.pool.get()?;
        let mut pipe = redis::pipe();
        let key = self.generate_key(k);

        pipe.get(&key);
        // ugh: https://github.com/mitsuhiko/redis-rs/pull/388#issuecomment-910919137
        let res: (Option<Vec<u8>>,) = pipe.query(&mut *conn)?;
        Ok(decode(res))
    }

    fn set(&self, k: K, v: V) -> Result<Option<V>, RedisCacheError> {
        let mut conn = self.pool.get()?;
        let mut pipe = redis::pipe();
        let key = self.generate_key(&k);

        pipe.get(&key);
        let val = rmp_serde::to_vec(&v)?;
        set_val(self.seconds, &mut pipe, key, &val);

        let res: (Option<Vec<u8>>,) = pipe.query(&mut *conn)?;
        Ok(decode(res))
    }

    fn remove(&self, k: &K) -> Result<Option<V>, RedisCacheError> {
        let mut conn = self.pool.get()?;
        let mut pipe = redis::pipe();
        let key = self.generate_key(k);

        pipe.get(&key);
        pipe.del(key).ignore();
        let res: (Option<Vec<u8>>,) = pipe.query(&mut *conn)?;
        Ok(decode(res))
    }

    fn clear(&self) -> Result<(), RedisCacheError> {
        use redis::Commands;
        refuse_to_clear_everything(&self.combined_prefix)?;
        let mut conn = self.pool.get()?;

        // delete each batch as it's found, so the keys never sit in memory, or in one DEL, at once
        let mut cursor = 0;
        loop {
            let (next, keys): (u64, Vec<String>) =
                scan(cursor, &self.combined_prefix).query(&mut *conn)?;
            if !keys.is_empty() {
                conn.del::<_, usize>(keys)?;
            }
            if next == 0 {
                return Ok(());
            }
            cursor = next;
        }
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

#[cfg(all(feature = "async", feature = "redis_tokio"))]
mod async_redis {
    use super::{
        DeserializeOwned, Display, PhantomData, RedisCacheBuildError, RedisCacheError, Serialize,
        combined_prefix, decode, refuse_to_clear_everything, resolve_connection_string, scan,
        set_val,
    };
    use crate::IOKashAsync;

    pub struct AsyncRedisCacheBuilder<K, V> {
        seconds: Option<u64>,
        namespace: Option<String>,
        prefix: String,
        connection_string: Option<String>,
        _phantom: PhantomData<(K, V)>,
    }

    impl<K, V> AsyncRedisCacheBuilder<K, V>
    where
        K: Display,
        V: Serialize + DeserializeOwned,
    {
        /// Initialize a `RedisCacheBuilder`
        #[must_use]
        pub fn new(prefix: &str, seconds: Option<u64>) -> AsyncRedisCacheBuilder<K, V> {
            Self {
                seconds,
                namespace: None,
                prefix: prefix.to_string(),
                connection_string: None,
                _phantom: PhantomData,
            }
        }

        /// Specify the cache ttl in seconds
        #[must_use]
        pub fn set_ttl(mut self, seconds: Option<u64>) -> Self {
            self.seconds = seconds;
            self
        }

        /// Set the namespace for cache keys. Defaults to `kash:`.
        /// Used to generate keys formatted as: `{namespace}{prefix}{key}`
        /// Note that no delimiters are implicitly added, so you may pass
        /// an empty string if you want there to be no namespace on keys.
        #[must_use]
        pub fn set_namespace(mut self, namespace: &str) -> Self {
            self.namespace = Some(namespace.to_string());
            self
        }

        /// Set the prefix for cache keys
        /// Used to generate keys formatted as: `{namespace}{prefix}{key}`
        /// Note that no delimiters are implicitly added, so you may pass
        /// an empty string if you want there to be no prefix on keys.
        #[must_use]
        pub fn set_prefix(mut self, prefix: &str) -> Self {
            self.prefix = prefix.to_string();
            self
        }

        /// Set the connection string for redis
        #[must_use]
        pub fn set_connection_string(mut self, cs: &str) -> Self {
            self.connection_string = Some(cs.to_string());
            self
        }

        /// Return the current connection string or load from the env var: `KASH_REDIS_CONNECTION_STRING`
        ///
        /// # Errors
        ///
        /// Will return `RedisCacheBuildError::MissingConnectionString` if connection string is not set
        pub fn connection_string(&self) -> Result<String, RedisCacheBuildError> {
            resolve_connection_string(self.connection_string.as_ref())
        }

        /// The last step in building a `RedisCache` is to call `build()`
        ///
        /// # Errors
        ///
        /// Will return a `RedisCacheBuildError`, depending on the error
        pub async fn build(self) -> Result<AsyncRedisCache<K, V>, RedisCacheBuildError> {
            in_tokio_runtime()?;
            let connection_string = self.connection_string()?;
            let client = redis::Client::open(connection_string.as_str())?;
            // shared by all futures, and unlike a plain multiplexed connection, reconnects when the
            // connection drops, e.g. on a redis restart
            let connection = redis::aio::ConnectionManager::new(client).await?;

            Ok(AsyncRedisCache {
                seconds: self.seconds,
                connection,
                combined_prefix: combined_prefix(self.namespace.as_deref(), &self.prefix),
                connection_string,
                _phantom: PhantomData,
            })
        }
    }

    /// redis' async connection spawns tokio tasks, which panics outside a tokio runtime
    fn in_tokio_runtime() -> Result<(), redis::RedisError> {
        tokio::runtime::Handle::try_current()
            .map(drop)
            .map_err(|_| {
                redis::RedisError::from((
                    redis::ErrorKind::Client,
                    "an async redis cache needs a tokio runtime",
                ))
            })
    }

    /// Cache store backed by redis
    ///
    /// Values have a ttl applied and enforced by redis.
    /// Uses a `redis::aio::ConnectionManager` under the hood, which reconnects when the connection drops.
    /// It needs a tokio runtime: outside one, building it and its calls fail.
    pub struct AsyncRedisCache<K, V> {
        pub(super) seconds: Option<u64>,
        combined_prefix: String,
        connection_string: String,
        connection: redis::aio::ConnectionManager,
        _phantom: PhantomData<(K, V)>,
    }

    impl<K, V> AsyncRedisCache<K, V>
    where
        K: Display + Send + Sync,
        V: Serialize + DeserializeOwned + Send + Sync,
    {
        /// The connection, in a tokio runtime only: outside one, redis' would panic
        fn connection(&self) -> Result<redis::aio::ConnectionManager, redis::RedisError> {
            in_tokio_runtime()?;
            Ok(self.connection.clone())
        }

        #[allow(clippy::new_ret_no_self)]
        /// Initialize an `AsyncRedisCacheBuilder`
        #[must_use]
        pub fn new(prefix: &str, seconds: Option<u64>) -> AsyncRedisCacheBuilder<K, V> {
            AsyncRedisCacheBuilder::new(prefix, seconds)
        }

        fn generate_key(&self, key: impl Display) -> String {
            format!("{}{key}", self.combined_prefix)
        }

        /// Return the redis connection string used
        #[must_use]
        pub fn connection_string(&self) -> &str {
            &self.connection_string
        }
    }

    #[async_trait::async_trait]
    impl<K, V> IOKashAsync<K, V> for AsyncRedisCache<K, V>
    where
        K: Display + Send + Sync,
        V: Serialize + DeserializeOwned + Send + Sync,
    {
        type Error = RedisCacheError;

        /// Get a cached value
        async fn get(&self, k: &K) -> Result<Option<V>, Self::Error> {
            let mut conn = self.connection()?;
            let mut pipe = redis::pipe();
            let key = self.generate_key(k);

            pipe.get(&key);
            let res: (Option<Vec<u8>>,) = pipe.query_async(&mut conn).await?;
            Ok(decode(res))
        }

        /// Set a cached value
        async fn set(&self, k: K, v: V) -> Result<Option<V>, Self::Error> {
            let mut conn = self.connection()?;
            let mut pipe = redis::pipe();
            let key = self.generate_key(&k);

            pipe.get(&key);
            let val = rmp_serde::to_vec(&v)?;
            set_val(self.seconds, &mut pipe, key, &val);

            let res: (Option<Vec<u8>>,) = pipe.query_async(&mut conn).await?;
            Ok(decode(res))
        }

        /// Remove a cached value
        async fn remove(&self, k: &K) -> Result<Option<V>, Self::Error> {
            let mut conn = self.connection()?;
            let mut pipe = redis::pipe();
            let key = self.generate_key(k);

            pipe.get(&key);
            pipe.del(&key).ignore();
            let res: (Option<Vec<u8>>,) = pipe.query_async(&mut conn).await?;
            Ok(decode(res))
        }

        async fn clear(&self) -> Result<(), RedisCacheError> {
            use redis::AsyncCommands;
            refuse_to_clear_everything(&self.combined_prefix)?;
            let mut conn = self.connection()?;

            // delete each batch as it's found, so the keys never sit in memory, or in one DEL, at once
            let mut cursor = 0;
            loop {
                let (next, keys): (u64, Vec<String>) = scan(cursor, &self.combined_prefix)
                    .query_async(&mut conn)
                    .await?;
                if !keys.is_empty() {
                    conn.del::<_, usize>(keys).await?;
                }
                if next == 0 {
                    return Ok(());
                }
                cursor = next;
            }
        }

        /// Return the ttl of cached values (time to eviction)
        fn ttl(&self) -> Option<u64> {
            self.seconds
        }

        /// Set the ttl of cached values, returns the old value
        fn set_ttl(&mut self, seconds: u64) -> Option<u64> {
            self.seconds.replace(seconds)
        }

        /// Remove the ttl of cached values, returns the old value
        fn unset_ttl(&mut self) -> Option<u64> {
            self.seconds.take()
        }
    }

    #[allow(clippy::unwrap_used)]
    #[cfg(test)]
    mod tests {
        use super::super::ENV_KEY;
        use super::super::tests::{now_millis, raw_conn};
        use super::*;
        use std::thread::sleep;
        use std::time::Duration;

        #[tokio::test]
        async fn test_async_redis_cache() {
            let mut c: AsyncRedisCache<u32, u32> =
                AsyncRedisCache::new(&format!("{}:async-redis-cache-test", now_millis()), Some(2))
                    .build()
                    .await
                    .unwrap();

            assert!(c.get(&1).await.unwrap().is_none());

            assert!(c.set(1, 100).await.unwrap().is_none());
            assert!(c.get(&1).await.unwrap().is_some());

            sleep(Duration::new(2, 500_000));
            assert!(c.get(&1).await.unwrap().is_none());

            let old = c.set_ttl(1).unwrap();
            assert_eq!(2, old);
            assert!(c.set(1, 100).await.unwrap().is_none());
            assert!(c.get(&1).await.unwrap().is_some());

            sleep(Duration::new(1, 600_000));
            assert!(c.get(&1).await.unwrap().is_none());

            c.set_ttl(10).unwrap();
            assert!(c.set(1, 100).await.unwrap().is_none());
            assert!(c.set(2, 100).await.unwrap().is_none());
            assert_eq!(c.get(&1).await.unwrap().unwrap(), 100);
            assert_eq!(c.get(&1).await.unwrap().unwrap(), 100);
        }

        async fn cache<V>(name: &str, ttl: Option<u64>) -> AsyncRedisCache<u32, V>
        where
            V: Serialize + DeserializeOwned + Send + Sync,
        {
            AsyncRedisCache::new(&format!("{}:async-{name}:", now_millis()), ttl)
                .build()
                .await
                .unwrap()
        }

        #[tokio::test]
        async fn clear_on_an_empty_cache_is_ok() {
            let c: AsyncRedisCache<u32, u32> = cache("clear-empty", None).await;
            c.clear().await.unwrap();
            c.set(1, 1).await.unwrap();
            c.clear().await.unwrap();
            c.clear().await.unwrap();
            assert!(c.get(&1).await.unwrap().is_none());
        }

        #[tokio::test]
        async fn clear_deletes_more_keys_than_one_scan_returns() {
            let c: AsyncRedisCache<u32, u32> = cache("clear-many", None).await;
            for i in 0..2500 {
                c.set(i, i).await.unwrap();
            }
            c.clear().await.unwrap();
            let pattern = super::super::scan_pattern(&c.combined_prefix);
            let left: Vec<String> = redis::Commands::keys(&mut raw_conn(), pattern).unwrap();
            assert!(left.is_empty(), "{} keys left", left.len());
        }

        #[tokio::test]
        async fn clear_refuses_an_empty_namespace_and_prefix() {
            let other: AsyncRedisCache<u32, u32> = cache("clear-refused", None).await;
            other.set(1, 1).await.unwrap();
            let everything: AsyncRedisCache<u32, u32> = AsyncRedisCache::new("", None)
                .set_namespace("")
                .build()
                .await
                .unwrap();
            assert!(everything.clear().await.is_err());
            assert_eq!(other.get(&1).await.unwrap(), Some(1));
        }

        #[tokio::test]
        async fn reconnects_when_the_connection_drops() {
            let c: AsyncRedisCache<u32, u32> = cache("reconnects", None).await;
            c.set(1, 1).await.unwrap();
            let id: i64 = redis::cmd("CLIENT")
                .arg("ID")
                .query_async(&mut c.connection.clone())
                .await
                .unwrap();
            let _: () = redis::cmd("CLIENT")
                .arg("KILL")
                .arg("ID")
                .arg(id)
                .query(&mut raw_conn())
                .unwrap();

            // the call that finds the connection dropped may fail; the ones after it must not
            let mut reconnected = false;
            for _ in 0..50 {
                if c.get(&1).await.is_ok() {
                    reconnected = true;
                    break;
                }
                tokio::time::sleep(Duration::from_millis(100)).await;
            }
            assert!(reconnected);
            assert_eq!(c.get(&1).await.unwrap(), Some(1));
        }

        #[tokio::test]
        async fn clear_treats_glob_characters_in_the_prefix_literally() {
            for (own, other) in [("a*", "ab"), ("a?", "ab"), ("a[b]", "ab"), ("a\\b", "ab")] {
                let ts = now_millis();
                let own: AsyncRedisCache<u32, u32> =
                    AsyncRedisCache::new(&format!("{ts}:async-glob:{own}:"), None)
                        .build()
                        .await
                        .unwrap();
                let other: AsyncRedisCache<u32, u32> =
                    AsyncRedisCache::new(&format!("{ts}:async-glob:{other}:"), None)
                        .build()
                        .await
                        .unwrap();
                own.set(1, 10).await.unwrap();
                other.set(1, 20).await.unwrap();

                own.clear().await.unwrap();

                assert_eq!(own.get(&1).await.unwrap(), None, "own keys must be cleared");
                assert_eq!(
                    other.get(&1).await.unwrap(),
                    Some(20),
                    "other keys must survive"
                );
                other.clear().await.unwrap();
            }
        }

        #[tokio::test]
        async fn remove_and_set_return_the_previous_value() {
            let c: AsyncRedisCache<u32, String> = cache("remove-set", None).await;
            assert_eq!(c.remove(&1).await.unwrap(), None);
            assert_eq!(c.set(1, "a".into()).await.unwrap(), None);
            assert_eq!(c.set(1, "b".into()).await.unwrap(), Some("a".into()));
            assert_eq!(c.remove(&1).await.unwrap(), Some("b".into()));
            assert_eq!(c.remove(&1).await.unwrap(), None);
            assert_eq!(c.get(&1).await.unwrap(), None);
        }

        #[tokio::test]
        async fn unset_ttl_keeps_values_forever() {
            let mut c: AsyncRedisCache<u32, u32> = cache("unset-ttl", Some(1)).await;
            assert_eq!(c.ttl(), Some(1));
            assert_eq!(c.unset_ttl(), Some(1));
            assert_eq!(c.ttl(), None);
            assert_eq!(c.unset_ttl(), None);

            c.set(1, 10).await.unwrap();
            let ttl: i64 = redis::Commands::ttl(&mut raw_conn(), c.generate_key(1)).unwrap();
            assert_eq!(ttl, -1, "stored without an expiry");
            assert_eq!(c.get(&1).await.unwrap(), Some(10));
            c.clear().await.unwrap();
        }

        #[tokio::test]
        async fn zero_ttl_expires_immediately() {
            let mut c: AsyncRedisCache<u32, u32> = cache("zero-ttl", None).await;
            c.set(1, 10).await.unwrap();
            assert_eq!(c.set_ttl(0), None);
            assert_eq!(c.set(1, 20).await.unwrap(), Some(10));
            assert_eq!(c.get(&1).await.unwrap(), None);
        }

        #[tokio::test]
        async fn undecodable_values_are_a_cache_miss() {
            let prefix = format!("{}:async-undecodable:", now_millis());
            let strings: AsyncRedisCache<u32, String> =
                AsyncRedisCache::new(&prefix, None).build().await.unwrap();
            let numbers: AsyncRedisCache<u32, u32> =
                AsyncRedisCache::new(&prefix, None).build().await.unwrap();

            strings.set(1, "not a number".into()).await.unwrap();
            assert_eq!(numbers.get(&1).await.unwrap(), None);
            assert_eq!(numbers.set(1, 5).await.unwrap(), None);
            assert_eq!(numbers.get(&1).await.unwrap(), Some(5));
            numbers.clear().await.unwrap();
        }

        #[tokio::test]
        async fn builder_options_are_applied() {
            let cs = std::env::var(ENV_KEY).unwrap();
            let ts = now_millis();
            let builder = AsyncRedisCache::<u32, u32>::new("ignored", None)
                .set_namespace(&format!("{ts}:async-ns:"))
                .set_prefix("pre:")
                .set_ttl(Some(60))
                .set_connection_string(&cs);
            assert_eq!(builder.connection_string().unwrap(), cs);
            let c = builder.build().await.unwrap();
            assert_eq!(c.connection_string(), cs);
            assert_eq!(c.ttl(), Some(60));

            c.set(7, 70).await.unwrap();
            let key = format!("{ts}:async-ns:pre:7");
            let ttl: i64 = redis::Commands::ttl(&mut raw_conn(), &key).unwrap();
            assert!((1..=60).contains(&ttl), "ttl was {ttl}");
            c.clear().await.unwrap();
        }

        #[tokio::test]
        async fn invalid_connection_string_is_an_error() {
            let res = AsyncRedisCache::<u32, u32>::new("x", None)
                .set_connection_string("not a url")
                .build()
                .await;
            assert!(matches!(res, Err(RedisCacheBuildError::Connection(_))));
        }
    }
}

// a value that no longer decodes (e.g. the value type changed) is a miss, so it gets recomputed
fn decode<V: DeserializeOwned>(res: (Option<Vec<u8>>,)) -> Option<V> {
    rmp_serde::from_slice(&res.0?).ok()
}

fn set_val(seconds: Option<u64>, pipe: &mut Pipeline, key: String, val: &[u8]) {
    match seconds {
        // redis rejects `EX 0`; a zero ttl means the value expires at once
        Some(0) => pipe.del(key).ignore(),
        Some(seconds) => pipe.set_ex(key, val, seconds).ignore(),
        None => pipe.set(key, val).ignore(),
    };
}

fn resolve_connection_string(cs: Option<&String>) -> Result<String, RedisCacheBuildError> {
    cs.cloned().map_or_else(
        || {
            std::env::var(ENV_KEY).map_err(|error| RedisCacheBuildError::MissingConnectionString {
                env_key: ENV_KEY.to_string(),
                error,
            })
        },
        Ok,
    )
}

fn combined_prefix(namespace: Option<&str>, prefix: &str) -> String {
    format!("{}{prefix}", namespace.unwrap_or(DEFAULT_NAMESPACE))
}

/// One SCAN round trip for keys under `prefix`, 1000 per trip instead of redis' default of 10
fn scan(cursor: u64, prefix: &str) -> redis::Cmd {
    let mut cmd = redis::cmd("SCAN");
    cmd.arg(cursor)
        .arg("MATCH")
        .arg(scan_pattern(prefix))
        .arg("COUNT")
        .arg(1000);
    cmd
}

/// Clearing an empty prefix would delete every key of the database, kash's or not
fn refuse_to_clear_everything(prefix: &str) -> Result<(), redis::RedisError> {
    if prefix.is_empty() {
        return Err(redis::RedisError::from((
            redis::ErrorKind::Client,
            "refusing to clear a cache with an empty namespace and prefix, which would delete every key",
        )));
    }
    Ok(())
}

// SCAN's MATCH is a glob, so glob characters in the prefix must match literally
fn scan_pattern(prefix: &str) -> String {
    let mut pattern = String::new();
    for c in prefix.chars() {
        if matches!(c, '*' | '?' | '[' | ']' | '\\') {
            pattern.push('\\');
        }
        pattern.push(c);
    }
    pattern.push('*');
    pattern
}

#[cfg(all(feature = "async", feature = "redis_tokio"))]
#[cfg_attr(docsrs, doc(cfg(all(feature = "async", feature = "redis_tokio"))))]
pub use async_redis::{AsyncRedisCache, AsyncRedisCacheBuilder};

#[allow(clippy::unwrap_used)]
#[cfg(test)]
/// Cache store tests
mod tests {
    use std::thread::sleep;
    use std::time::Duration;

    use super::*;

    pub(super) fn now_millis() -> u128 {
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_millis()
    }

    #[test]
    fn redis_cache() {
        let mut c: RedisCache<u32, u32> =
            RedisCache::new(&format!("{}:redis-cache-test", now_millis()), Some(2))
                .set_namespace("in-tests:")
                .build()
                .unwrap();

        assert!(c.get(&1).unwrap().is_none());

        assert!(c.set(1, 100).unwrap().is_none());
        assert!(c.get(&1).unwrap().is_some());

        sleep(Duration::new(2, 500_000));
        assert!(c.get(&1).unwrap().is_none());

        let old = c.set_ttl(1).unwrap();
        assert_eq!(2, old);
        assert!(c.set(1, 100).unwrap().is_none());
        assert!(c.get(&1).unwrap().is_some());

        sleep(Duration::new(1, 600_000));
        assert!(c.get(&1).unwrap().is_none());

        c.set_ttl(10).unwrap();
        assert!(c.set(1, 100).unwrap().is_none());
        assert!(c.set(2, 100).unwrap().is_none());
        assert_eq!(c.get(&1).unwrap().unwrap(), 100);
        assert_eq!(c.get(&1).unwrap().unwrap(), 100);
    }

    #[test]
    fn remove() {
        let c: RedisCache<u32, u32> = RedisCache::new(
            &format!("{}:redis-cache-test-remove", now_millis()),
            Some(3600),
        )
        .build()
        .unwrap();

        assert!(c.set(1, 100).unwrap().is_none());
        assert!(c.set(2, 200).unwrap().is_none());
        assert!(c.set(3, 300).unwrap().is_none());

        assert_eq!(100, c.remove(&1).unwrap().unwrap());
    }

    #[test]
    fn clear() {
        let c: RedisCache<u32, u32> = RedisCache::new(
            &format!("{}:redis-cache-test-clear", now_millis()),
            Some(3600),
        )
        .build()
        .unwrap();

        assert!(c.set(1, 100).unwrap().is_none());
        assert!(c.set(2, 200).unwrap().is_none());
        assert!(c.set(3, 300).unwrap().is_none());

        c.clear().unwrap();

        assert!(c.get(&1).unwrap().is_none());
        assert!(c.get(&2).unwrap().is_none());
        assert!(c.get(&3).unwrap().is_none());
    }

    fn cache<V: Serialize + DeserializeOwned>(name: &str, ttl: Option<u64>) -> RedisCache<u32, V> {
        RedisCache::new(&format!("{}:{name}:", now_millis()), ttl)
            .build()
            .unwrap()
    }

    pub(super) fn raw_conn() -> redis::Connection {
        redis::Client::open(std::env::var(ENV_KEY).unwrap())
            .unwrap()
            .get_connection()
            .unwrap()
    }

    #[test]
    fn clear_on_an_empty_cache_is_ok() {
        let c: RedisCache<u32, u32> = cache("clear-empty", None);
        c.clear().unwrap();
        c.set(1, 1).unwrap();
        c.clear().unwrap();
        c.clear().unwrap();
        assert!(c.get(&1).unwrap().is_none());
    }

    #[test]
    fn clear_deletes_more_keys_than_one_scan_returns() {
        let c: RedisCache<u32, u32> = cache("clear-many", None);
        for i in 0..2500 {
            c.set(i, i).unwrap();
        }
        c.clear().unwrap();
        let left: Vec<String> =
            redis::Commands::keys(&mut raw_conn(), scan_pattern(&c.combined_prefix)).unwrap();
        assert!(left.is_empty(), "{} keys left", left.len());
    }

    #[test]
    fn clear_refuses_an_empty_namespace_and_prefix() {
        let other: RedisCache<u32, u32> = cache("clear-refused", None);
        other.set(1, 1).unwrap();
        let everything: RedisCache<u32, u32> =
            RedisCache::new("", None).set_namespace("").build().unwrap();
        assert!(everything.clear().is_err());
        assert_eq!(other.get(&1).unwrap(), Some(1));
    }

    #[test]
    fn clear_treats_glob_characters_in_the_prefix_literally() {
        // each `own` prefix is a glob pattern that matches the `other` prefix
        for (own, other) in [("a*", "ab"), ("a?", "ab"), ("a[b]", "ab"), ("a\\b", "ab")] {
            let ts = now_millis();
            let own: RedisCache<u32, u32> = RedisCache::new(&format!("{ts}:glob:{own}:"), None)
                .build()
                .unwrap();
            let other: RedisCache<u32, u32> = RedisCache::new(&format!("{ts}:glob:{other}:"), None)
                .build()
                .unwrap();
            own.set(1, 10).unwrap();
            other.set(1, 20).unwrap();

            own.clear().unwrap();

            assert_eq!(own.get(&1).unwrap(), None, "own keys must be cleared");
            assert_eq!(other.get(&1).unwrap(), Some(20), "other keys must survive");
            other.clear().unwrap();
        }
    }

    #[test]
    fn remove_returns_the_value_once() {
        let c: RedisCache<u32, u32> = cache("remove-once", None);
        assert_eq!(c.remove(&1).unwrap(), None);
        c.set(1, 10).unwrap();
        assert_eq!(c.remove(&1).unwrap(), Some(10));
        assert_eq!(c.remove(&1).unwrap(), None);
        assert_eq!(c.get(&1).unwrap(), None);
    }

    #[test]
    fn set_returns_the_previous_value() {
        let c: RedisCache<u32, String> = cache("set-prev", None);
        assert_eq!(c.set(1, "a".into()).unwrap(), None);
        assert_eq!(c.set(1, "b".into()).unwrap(), Some("a".into()));
        assert_eq!(c.set(2, "c".into()).unwrap(), None);
        assert_eq!(c.get(&1).unwrap(), Some("b".into()));
        assert_eq!(c.get(&2).unwrap(), Some("c".into()));
    }

    #[test]
    fn unset_ttl_keeps_values_forever() {
        let mut c: RedisCache<u32, u32> = cache("unset-ttl", Some(1));
        assert_eq!(c.ttl(), Some(1));
        assert_eq!(c.unset_ttl(), Some(1));
        assert_eq!(c.ttl(), None);
        assert_eq!(c.unset_ttl(), None);

        c.set(1, 10).unwrap();
        let ttl: i64 = redis::Commands::ttl(&mut raw_conn(), c.generate_key(1)).unwrap();
        assert_eq!(ttl, -1, "stored without an expiry");
        assert_eq!(c.get(&1).unwrap(), Some(10));
        c.clear().unwrap();
    }

    #[test]
    fn zero_ttl_expires_immediately() {
        let mut c: RedisCache<u32, u32> = cache("zero-ttl", None);
        c.set(1, 10).unwrap();
        assert_eq!(c.set_ttl(0), None);
        assert_eq!(c.set(1, 20).unwrap(), Some(10));
        assert_eq!(c.get(&1).unwrap(), None);
        assert_eq!(c.set(2, 30).unwrap(), None);
        assert_eq!(c.get(&2).unwrap(), None);
    }

    #[test]
    fn undecodable_values_are_a_cache_miss() {
        let prefix = format!("{}:undecodable:", now_millis());
        let strings: RedisCache<u32, String> = RedisCache::new(&prefix, None).build().unwrap();
        let numbers: RedisCache<u32, u32> = RedisCache::new(&prefix, None).build().unwrap();

        strings.set(1, "not a number".into()).unwrap();
        assert_eq!(numbers.get(&1).unwrap(), None);
        assert_eq!(numbers.set(1, 5).unwrap(), None);
        assert_eq!(numbers.get(&1).unwrap(), Some(5));

        strings.set(2, "not a number".into()).unwrap();
        assert_eq!(numbers.remove(&2).unwrap(), None);
        assert_eq!(strings.get(&2).unwrap(), None, "remove still deletes it");
        numbers.clear().unwrap();
    }

    #[test]
    fn builder_options_are_applied() {
        let cs = std::env::var(ENV_KEY).unwrap();
        let ts = now_millis();
        let c: RedisCache<u32, u32> = RedisCache::new("ignored", None)
            .set_namespace(&format!("{ts}:ns:"))
            .set_prefix("pre:")
            .set_ttl(60)
            .set_connection_string(&cs)
            .set_connection_pool_max_size(3)
            .set_connection_pool_min_idle(1)
            .set_connection_pool_max_lifetime(Duration::from_secs(60))
            .set_connection_pool_idle_timeout(Duration::from_secs(30))
            .build()
            .unwrap();
        assert_eq!(c.connection_string(), cs);
        assert_eq!(c.ttl(), Some(60));

        c.set(7, 70).unwrap();
        let key = format!("{ts}:ns:pre:7");
        let mut raw = raw_conn();
        assert!(redis::Commands::exists::<_, bool>(&mut raw, &key).unwrap());
        let ttl: i64 = redis::Commands::ttl(&mut raw, &key).unwrap();
        assert!((1..=60).contains(&ttl), "ttl was {ttl}");
        c.clear().unwrap();
    }

    #[test]
    fn empty_namespace_and_prefix() {
        let ts = now_millis();
        let c: RedisCache<String, u32> =
            RedisCache::new("", None).set_namespace("").build().unwrap();
        let key = format!("{ts}:bare-key");
        c.set(key.clone(), 1).unwrap();
        let mut raw = raw_conn();
        assert!(redis::Commands::exists::<_, bool>(&mut raw, &key).unwrap());
        assert_eq!(c.remove(&key).unwrap(), Some(1));
    }

    #[test]
    fn invalid_connection_string_is_an_error() {
        let res = RedisCache::<u32, u32>::new("x", None)
            .set_connection_string("not a url")
            .build();
        assert!(matches!(res, Err(RedisCacheBuildError::Connection(_))));
    }
}
