mod common;
mod io;
mod mem;

use crate::common::macro_args::MacroArgs;
use proc_macro::TokenStream;
use syn::{ItemFn, parse_macro_input};

/// Define a memoized function
///
/// By default, it keeps the cache in memory unless you define `disk` or `redis`.
///
/// In the attribute list below, `size`, `eviction_policy` are possible just if it's a memory cache.
///
/// # Attributes
///
/// - `name`: (optional, string) Specify the name for the generated cache. Defaults to CONSTANT_CASE name of the function.
///   A `disk` or `redis` cache without a `name` is named by the function's module path too, e.g. `my_crate::db::LOAD`,
///   so same-named functions of different modules don't share it. Methods of the same name in `impl` blocks of
///   one module do, unless you give them different `name`s.
/// - `size`: (optional, string) Specify to keep the number of entries in the cache. Default to unbounded.
/// - `eviction_policy`: (optional, string) Specify the eviction policy, valid options are "lfu" (Least Frequently Used) and "lru" (Least Recently Used). Defaults to "lfu".
/// - `ttl`: (optional, string) Specify a cache TTL in seconds. Defaults to unlimited amount of time.
/// - `key`: (optional, string) Specify a specific key to use. You need to define the following attributes for a custom `key`, e.g., `key(ty = "String", expr = r#"{ format!("{}:{}", arg1, arg2) }"#)`. By default, use all the arguments of the function as the key. `disk` and `redis` caches need it when the function has more than one argument.
///   - `ty`: (string) Specify type of the key. E.g, `ty = "String"`
///   - `expr`: (string expr) Specify an expression used to generate a cache key.
///     E.g., `expr = r#"{ format!("{}:{}", arg1, arg2) }"#`.
/// - `result`: (optional) If your function returns a `Result`, only cache `Ok` values returned by the function. (Read the note below about `Result`)
/// - `option`: (optional) If your function returns an `Option`, only cache `Some` values returned by the function.
/// - `in_impl`: (optional) Set it if your function is defined in an `impl` block, otherwise not.
///   The default key is the arguments only, not `self`, so all instances share cached values.
///   To cache per instance, put what identifies it in a custom `key`, e.g. `key(ty = "(u64, u32)", expr = "(self.id, n)")`.
/// - `redis`: (optional) Store cached values in Redis.
///   - `prefix_block`: (optional, string expr) specify an expression used to create the string used as a
///     prefix for all cache keys of this function, e.g. `prefix_block = r#"{ "my_prefix:" }"#`.
///     When not specified, the prefix is the cache's name and a `:`, e.g. `my_crate::db::LOAD:`, see `name`.
///     Consider using a unique separator at the end of the prefix, like ":" in the example above.
/// - `disk`: (optional) Store cached values on disk.
///   - `dir`: (optional, string) Specify directory of `disk` cache. The cache is the file `{name}_v2` in it, with
///     the `::` of the name as `.`, e.g. `my_crate.db.LOAD_v2`.
///   - `sync_to_disk_on_cache_change`: (optional) Specify whether to write each change to disk at once.
///   - `flush_every_ms`: (optional, string expr) An `Option<u64>` of how often, in milliseconds, a background
///     thread writes changes to disk otherwise. Default `Some(500)`. With `None`, they're only written with
///     `sync_to_disk_on_cache_change`, as the cache of a `#[kash]` function is never dropped.
///     See the docs of `kash::stores::DiskCacheBuilder::set_flush_every_ms` for more info.
///   - `connection_config`: (optional, string expr) Specify an expression which returns a `redb::Builder`
///     to give more control over the `disk` cache, e.g. the size of its in-memory cache.
///     See the docs of `kash::stores::DiskCacheBuilder::set_connection_config` for more info.
///
/// # Note
///
/// - If your function returns a `Result`:
///   - In cases you define `result` in `kash`, the `Err` variant can be anything.
///   - But in cases you want to cache the `Err` variant too (by _not_ defining `result` in `kash`), the error type must be `Clone`able. So in this case, you may need to `Arc` your error type.
/// - `disk` and `redis` caches don't fail the function when their store does: a failed read is a cache miss, and
///   a failed write still returns the computed value. Nor does a cache that can't be created, e.g. as redis is
///   down or another process has the disk cache open: the function runs uncached, and the next call tries to
///   create the cache again. An async `redis` cache needs a tokio runtime: outside one, the function runs
///   uncached too. The `get()` of a sync cache's static returns the cache, or the error creating it
///   failed with.
/// - Calls at once on a key a memory cache doesn't have yet run the function once: the others wait for its
///   value. With `result`, a call's error is its own, so the calls that waited for one run the function
///   themselves. `disk` and `redis` caches don't make calls wait: each call that misses runs the function.
///
#[proc_macro_attribute]
pub fn kash(args: TokenStream, input: TokenStream) -> TokenStream {
    let args = match MacroArgs::try_from(args) {
        Ok(args) => args,
        Err(e) => return e.write_errors().into(),
    };

    let input = parse_macro_input!(input as ItemFn);

    if let Err(e) = args.validate(&input) {
        return e.write_errors().into();
    }

    if args.redis.is_some() {
        io::redis::kash(&input, &args)
    } else if args.disk.is_some() {
        io::disk::kash(&input, &args)
    } else {
        mem::kash(&input, &args)
    }
}
