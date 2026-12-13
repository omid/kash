# Upgrading from 0.7.1 to 0.8.0

Most `#[kash]` code compiles unchanged. What needs attention:

- Rust 1.100 or newer.
- Disk and redis caches start empty: 0.8.0 doesn't read what 0.7.1 stored.
- Code that uses the static of a sync disk or redis cache, configures sled, or matches on kash's error
  variants.

[`CHANGELOG.md`](CHANGELOG.md) lists every change.

## Checklist

- [ ] Use Rust 1.100 or newer, and `kash = "0.8"`.
- [ ] Sync disk and redis statics: `CACHE.method()` becomes `CACHE.get()?.method()`.
- [ ] Disk caches: replace `sled::Config` with `redb::Builder`, and sled's `flush_every_ms` with kash's.
- [ ] Error types: drop the `From<DiskCacheError>`/`From<RedisCacheError>` impls and the removed
      variants.
- [ ] Memory caches: a custom `key(ty = "&T")` becomes `key(ty = "T")`.
- [ ] Features: replace `redis_connection_manager` with `redis_tokio`.
- [ ] Delete the old disk cache directories, and the old redis keys that have no ttl.

## Requirements

- MSRV is 1.100.
- kash uses `redis` 1.8. If your code passes `redis` types to kash, or reads the `redis::RedisError`
  inside `RedisCacheBuildError`, your own `redis` dependency needs to be 1.x.

## Code changes

### The static of a sync disk or redis cache

It was a `once_cell::sync::Lazy` that derefs to the cache, and panicked when the cache couldn't be
created (redis down on the first call, the disk cache open in another process), then on every later
call too. It is now a `kash::RetryLazy`: `get()` returns the cache, or the error creating it failed
with, and the next call tries again.

Before:

```rust
#[kash(disk)]
fn load(id: u32) -> Result<String, MyError> { ... }

LOAD.remove(&id)?;
```

After:

```rust
LOAD.get()?.remove(&id)?; // `MyError` needs `From<kash::stores::DiskCacheBuildError>`

// or, to skip a cache that isn't there:
if let Ok(cache) = LOAD.get() {
    cache.remove(&id)?;
}
```

The error is a `kash::stores::DiskCacheBuildError` or a `kash::stores::RedisCacheBuildError`. With
`in_impl`, it is `Self::load_get_cache_ident().get()?`.

Memory caches and async disk and redis caches keep their statics, a `once_cell::sync::Lazy` and a
`kash::async_sync::OnceCell`.

### Error types of disk and redis cached functions

Store errors no longer fail the function: a failed read is a cache miss, and a failed write still
returns the computed value. So:

- The function's error type no longer needs `From<DiskCacheError>` or `From<RedisCacheError>`. Delete
  these impls unless you use them elsewhere.
- `DiskCacheError::CacheDeserializationError`, `RedisCacheError::CacheDeserializationError` and
  `DiskCacheBuildError::MissingPath` are gone. Delete the match arms on them: a value that doesn't
  decode is a cache miss now, and `MissingPath` was never returned.
- `DiskCacheBuildError::ConnectionError` and `DiskCacheError::StorageError` wrap a `redb::Error`
  instead of a `sled::Error`.

If a failing function told you that redis was down or the disk was full, it no longer does. The
cache's own methods still return these errors.

### The disk store is redb instead of sled

sled 0.34 pulls in two unmaintained crates. The API keeps its names; only the places that exposed sled
types now expose redb's.

- `#[kash(disk(connection_config = ...))]` and `DiskCacheBuilder::set_connection_config` take a
  `redb::Builder` instead of a `sled::Config`. kash doesn't re-export redb, so add `redb = "5"` to your
  dependencies. `redb::Builder`'s setters take `&mut self`, so build it in a block.
- sled's `flush_every_ms` is now kash's: `#[kash(disk(flush_every_ms = ...))]` or
  `DiskCacheBuilder::set_flush_every_ms`. The default is still 500ms: a background thread per cache
  writes the changes to disk that often. With `None` there's no thread, and changes are written when
  the cache is dropped, or on every change with `sync_to_disk_on_cache_change`.
- `DiskCache::connection()` and `connection_mut()` return a `redb::Database`.
- sled options without a redb counterpart, like compression, are gone. sled's `cache_capacity` is
  redb's `set_cache_size`.

Before:

```rust
#[kash(disk(connection_config = r#"sled::Config::new().cache_capacity(64 * 1024 * 1024).flush_every_ms(Some(1000))"#))]
```

After:

```rust
#[kash(disk(
    connection_config = "{ let mut config = redb::Builder::new(); config.set_cache_size(64 * 1024 * 1024); config }",
    flush_every_ms = "Some(1000)"
))]
```

Don't set redb's `ConcurrencyMode::SingleWriter` or `MultiWriter`: redb refuses the non-durable
commits kash makes in these modes, so the cache never caches. This is a known limitation.

### Custom key types of memory caches

A memory cache dropped a leading `&` from a custom `key` type, so `key(ty = "&String", ...)` meant
`String`. The type is now used as written, as disk and redis caches always did:

```rust
#[kash(key(ty = "String", expr = r#"format!("{a}{b}")"#))] // was `ty = "&String"`
fn joined(a: &str, b: &str) -> String { ... }
```

### Removed re-exports

The hidden `kash::instant` and `kash::async_sync::{Mutex, RwLock}` re-exports are gone. Use
`std::time::Instant`, or the `instant` and `tokio` crates directly. `kash::async_sync::OnceCell`
stays.

### Features

- `redis_tokio` always uses redis' `ConnectionManager`, which reconnects when the connection drops.
  `redis_connection_manager` only enables `redis_tokio` now, and is kept for compatibility; on its own
  it didn't compile in 0.7.1.
- `async` pulls in the `tokio` crate, for the cell that holds an async disk or redis cache.
- `redis_tokio` no longer enables redis' `tls` feature, which redis 1.x doesn't have. TLS still works
  through `tokio-native-tls-comp`, which it still enables.

## Cached data

Memory caches are unaffected. Disk and redis caches start empty after the upgrade.

### Disk

0.7.1 stored a cache in a sled directory, `{NAME}_v1`. 0.8.0 stores it in a redb file:
`{module.path.NAME}_v2`, or `{NAME}_v2` with `name`. 0.8.0 doesn't read the old directories, so delete
them. Without `dir`, they are in `{exe name}_kash_disk_cache` in the platform's cache directory:
`~/.cache` on Linux, `~/Library/Caches` on macOS, `%LOCALAPPDATA%` on Windows.

```sh
rm -r ~/.cache/my_app_kash_disk_cache/*_v1
```

### Redis

Without `name`, a cache is named by the module path of its function too, so same-named functions of
different modules no longer share keys. The prefix also ends with a `:`, so `fn load` with key `15`
no longer shares a key with `fn load1` with key `5`.

| `#[kash(redis)] fn load` in `my_crate::db` | 0.7.1          | 0.8.0                        |
| ------------------------------------------ | -------------- | ---------------------------- |
| without `name`                             | `kash:LOAD15`  | `kash:my_crate::db::LOAD:15` |
| with `name = "users"`                      | `kash:USERS15` | `kash:USERS:15`              |
| with `prefix_block`                        | unchanged      | unchanged                    |

With a `prefix_block`, the keys and the stored values are unchanged, so 0.8.0 reads the old values.

Otherwise, the old keys with a ttl expire on their own. The ones without a ttl stay until you delete
them. Delete them before the first 0.8.0 deploy: after it, the pattern also matches the new keys of a
cache with a `name`. The pattern also matches other caches whose name starts the same way, like
`LOADER`, so look at what it matches first:

```sh
redis-cli --scan --pattern 'kash:LOAD*'
redis-cli --scan --pattern 'kash:LOAD*' | xargs -r redis-cli del
```

## Behaviour changes that need no code change

- A disk or redis cache that can't be created no longer panics: the function runs uncached, and the
  next call tries to create the cache again.
- A stored value that doesn't decode, e.g. after the return type changed, is a cache miss instead of
  an error on every call.
- Calls at once on a key a memory cache doesn't have yet run the function once, and the others wait
  for its value. With `result`, the calls that waited for a call that failed run the function
  themselves.
- A memory cache's `ttl` over 1000 years is capped at 1000 years instead of panicking on every call.
- Redis caches: a ttl of `0` expires the value at once instead of failing every `set`, and
  `unset_ttl` works instead of doing nothing. `clear()`:
  - returns an error for an empty namespace and prefix, instead of deleting every key of the database;
  - takes glob characters in the prefix literally;
  - deletes the keys batch by batch, instead of in one `DEL` that blocked redis on big caches.
- Async redis caches reconnect after their connection drops. Outside a tokio runtime, the function runs
  uncached instead of panicking.
