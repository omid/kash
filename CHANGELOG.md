# Changelog

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [0.8.0] - 2026-12-11

See [`UPGRADING.md`](UPGRADING.md) for how to upgrade from 0.7.1.

### Added

- `unset_ttl` for `RedisCache` and `AsyncRedisCache`; it was a no-op before.
- `make coverage` target. `make ci`, and so CI, fails when line coverage is below 90%.
- `disk` and `redis` caches for functions without arguments.
- `make check/audit` checks the dependencies against the RustSec advisory database. `make ci`, and so CI, fails on vulnerable, unmaintained, unsound and yanked crates.
- `make check/features` builds every pair of features, with `default`, and runs the doc tests with just the default features; `make ci`, and so CI, runs it.
- CI runs the tests on Windows and macOS, and with the MSRV and nightly Rust, too. Their runners have no redis, so they build the redis code without running its tests.
- Publishing a GitHub release whose tag is the version, like `v0.8.0`, publishes `kash_macros` and `kash` to crates.io, through crates.io's trusted publishing.

### Changed

- Set MSRV to 1.100
- Upgrade `redis` to 1.8, `darling` to 0.24 and `syn` to 3. The `redis_tokio` feature no longer enables `redis/tls`; it still enables `redis/tokio-native-tls-comp`
- Calls at once on a key a memory cache doesn't have yet run the function once, and the others wait for its value; before, each ran it, unless the cache had `option`. With `result`, the calls that waited for a call that failed run the function themselves, as its error isn't theirs.
- A `disk` or `redis` cache without a `name` is named by the module path of its function too, e.g. `my_crate.db.LOAD_v2` on disk and `kash:my_crate::db::LOAD:` in redis, so same-named functions of different modules no longer share a cache. The default redis key prefix also ends with a `:` now, so `fn a` with key `15` no longer shares a key with `fn a1` with key `5`. Methods of the same name in `impl` blocks of one module still share a cache, unless they get different `name`s. Keys cached by older versions are not reused.
- A stored value that can't be decoded (e.g. after the value type changed) is now a cache miss in disk and redis caches, instead of an error on every call. `DiskCache::remove_expired_entries` removes such values too.
- `disk` and `redis` caches of functions with more than one argument now ask for a `key` in a clear compile error, instead of failing on a missing `Display`/`ToString` for the argument tuple.
- Document that the default key of `in_impl` methods leaves `self` out.
- Faster disk cache hits: `get` decodes the value once and no longer writes it back.
- Faster `#[kash]` functions: the generated code builds the key once, and returns disk and redis hits without a clone.
- Redis `clear()` scans 1000 keys per round trip instead of redis' default of 10, and deletes them batch by batch as it scans, instead of collecting them all for one `DEL`, which blocked redis on big caches.
- `make ci` runs the tests once, through `make coverage`.
- The disk store uses `redb` instead of `sled` 0.34, which pulls in two unmaintained crates (`instant` and `fxhash`). A disk cache is now one file, `{NAME}_v2`, so caches written by older versions are not read; their `{NAME}_v1` directories can be deleted.
  - `DiskCache::connection()` and `connection_mut()` return a `redb::Database`.
  - `DiskCacheBuilder::set_connection_config` and `#[kash(disk(connection_config = ...))]` take a `redb::Builder` instead of a `sled::Config`.
  - `DiskCacheBuildError::ConnectionError` and `DiskCacheError::StorageError` wrap a `redb::Error`.
  - sled's `flush_every_ms` is now `DiskCacheBuilder::set_flush_every_ms` and `#[kash(disk(flush_every_ms = "Some(1000)"))]`, with the same default of 500ms: a background thread per cache writes the changes to disk that often.
- Store errors no longer fail `disk` and `redis` cached functions: a failed read is a cache miss, and a failed write still returns the computed value. So their error types no longer need `From<DiskCacheError>` or `From<RedisCacheError>`.
- The static of a sync `disk` or `redis` cache is a `kash::RetryLazy` instead of a `once_cell::sync::Lazy`, and no longer derefs to the cache: its `get()` returns the cache, or the error creating it failed with, e.g. `KASH_SLEEP_SECS.get()?.remove(&2)`.
- The `async` feature enables `tokio`, for the cell that holds an async cache.
- A custom `key` type of a memory cache is used as written, as `disk` and `redis` caches do. It used to drop a leading `&`, so `&'static str` became `str` and didn't compile; if you wrote `&T` to mean `T`, write `T`.
- Async redis caches always use the `ConnectionManager` of `redis`, which reconnects when the connection drops: `redis_tokio` enables `redis/connection-manager`, and `redis_connection_manager` is only kept for compatibility.
- `redis_connection_manager` enables `redis_tokio`; on its own it did not compile, as the connection manager of `redis` needs tokio.

### Fixed

- `#[kash(option)]` on an `async fn` did not compile.
- `#[kash(disk, in_impl)]` and `#[kash(redis, in_impl)]` on methods taking `self` did not compile.
- A `key` expression with operators, like `expr = "a + b"`, did not compile.
- Redis `clear()` failed on an empty cache, and with glob characters (`*?[]\`) in the prefix it cleared other caches' keys while keeping its own.
- A redis ttl of `0` failed every `set`; the value now expires at once, like in the other stores.
- Functions taking `&str`, `&[T]` or other borrowed unsized types did not compile; they are now keyed by the owned type, e.g. `String` and `Vec<T>`.
- The docs listed an `ahash` feature that does not exist.
- `DiskCache::remove_expired_entries` could delete a value that a concurrent `set` had just refreshed, and skipped entries it failed to read.
- `#[kash(disk)]` on an `async fn` did not compile without the `tokio` feature, which only `redis_tokio` enabled.
- A `disk` or `redis` cache that couldn't be created, e.g. because redis was down on the first call or another process had the disk cache open, made the cached function panic, and on every later call until the process restarted. The function now runs uncached, and the next call tries to create the cache again.
- A memory cache with a `ttl` over 1000 years panicked on every call, as moka refuses it; such a ttl is capped at 1000 years, as good as forever.
- `DiskCacheBuilder::build` without a directory panicked when there was neither a home nor a current directory; it returns an error then.
- An async `redis` cache panicked when used outside a tokio runtime, e.g. on another executor, as redis' connection spawns tokio tasks. Building it and its calls now fail there instead, so the function runs uncached.
- Two `#[kash(disk)]` functions of the same name in different modules opened the same disk cache, so the second one panicked; two `#[kash(redis)]` ones shared their keys, so one could return the other's values.
- The code generated for `disk` and `redis` caches used relative `kash::` paths, so a local item named `kash` broke it.
- Function arguments bound by `_`, `ref x` or `x @ pattern` did not compile.
- `disk` and `redis` caches of functions returning another wrapper than `Result`, like `Option<T>`, got type errors in the generated code instead of the clear "must return `Result`" error.
- A method taking `self` without `in_impl` got errors about the generated code; it now gets "methods taking `self` need `in_impl`".
- An async redis cache without `redis_connection_manager` never reconnected after its connection dropped, e.g. on a redis restart, so every later call failed until the process restarted.
- Redis `clear()` with an empty namespace and prefix deleted every key of the database, kash's or not; it now returns an error.
- The `redis-async` example could be built without `redis_tokio`, which it needs.
- The crate docs' doc tests failed without `--all-features`, and their examples implemented `From<RedisCacheError>`/`From<DiskCacheError>`, which store errors no longer need.
- Out-of-date docs: the redis key prefix, a `create` argument and a "custom creation block" that no longer exist, and the disk cache path of the `disk` example.

### Removed

- `DiskCacheError::CacheDeserializationError` and `RedisCacheError::CacheDeserializationError`, as values that don't decode are now cache misses.
- `DiskCacheBuildError::MissingPath`, which was never returned.
- The `instant` dependency, and the hidden `kash::instant` and `kash::async_sync::{Mutex, RwLock}` re-exports, which the generated code doesn't use.
- The `futures-util` dependency, which redis `clear()` no longer needs.

## [0.7.1] - 2025-09-09

### Added

- Add ability to clear the io caches, like `redis` and `disk`.

## [0.7.0] - 2025-09-09

### Changed

- Conditionally remove `Clone`able need or Err type. So in cases you pass `result` to `kash`, when the return is `Result`, your Err type doesn't need to be `Clone`able.

## [0.6.0] - 2025-09-08

### Changed

- Update dependencies
- `disk::new`, `RedisCacheBuilder::new`, `RedisCacheBuilder::set_namespace` and `RedisCacheBuilder::set_prefix` only accepts `&str` now.

## [0.5.0] - 2024-10-28

### Changed

- Prefixed the variable names internally. Previously, naming your function variables as `key` or `result` could cause conflicts, but now the chances of collisions are reduced.
- When your functions return `Result`, errors must also be `Clone`able.
- Improve `moka` performance.
- Upgrade to edition 2024, so MSRV is 1.85

### Removed

- All memory calls are synced, so `sync_writes` flag is removed.
- Removed support of `async_std`. And `redis_async_std` feature flag.

## [0.4.0] - 2024-10-21

### Changed

- Now we use msgpack to store data in Redis, and not JSON.

  It's considered as a breaking change, since it will return error for existing caches. Because of this, the default Redis namespace has also changed.
  And you may need to clean the Redis cache manually.

### Removed

- Many `clone`s are remove from the Redis integration. So it's expected to becomes a little faster.
- Remove the dependency to `serde_json`

## [0.3.0] - 2024-10-18

### Added

- Add support for LFU caching, alongside the existing LRU cache

### Changed

- This version encounters a breaking change, because from this version on, the default algorithm is LFU.

  If you want to use LRU, you need to pass `eviction_policy="lru"`.

## [0.2.0] - 2024-10-17

### Changed

- Type of `ttl` in `kash` is string. So you can pass functions or consts.
- All `disk` and `redis` specific attributes, went inside parentheses. Like `#[kash(disk(dir = "/dir/"))]` instead of `#[kash(disk, disk_dir = "/dir/")]`
- Change `disk_dir` attribute to `dir`
- Change `cache_prefix_block` attribute to `prefix_block`
- Now `key` has two children elements, `ty` and `expr`. Basically `ty` is the old value of `key` and `expr` is the value of `convert`.

### Removed

- Remove `io_kash`, instead you can simply use `kash`
- `convert` attribute has been removed from the root of configurations. Use `expr` attribute inside `key` attribute. 

## [0.1.2] - 2024-10-14

### Removed

- Remove `map_error` param. Instead, you can impl `From<DiskCacheError>` or `From<RedisCacheError>` for your result.

## [0.1.1] - 2024-10-14

### Removed

- Remove `wrap_result` flag

## [0.1.0] - 2024-10-14

### Added

- Fork from the source project: https://github.com/jaemk/cached/
- Organize and cleanup some codes
- Set MSRV to 1.76
- Support functions inside `impl`
- Add edition 2021

### Changed

- `time` change to `ttl`
- Change custom implementation of memory cache and use `moka`

### Removed

- Remove wasm support, since `moka` doesn't support it
- Remove `cache!` declarative macro. Now you can only use attribute macros, like `#[kash]`
- Remove `#[once]` macro. Instead, you can use `#[cache]` with a custom `key` as `bool`, for example
- It's not possible anymore to use custom cache definitions, you may need to use `cached` library instead
