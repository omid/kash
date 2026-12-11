//! `#[kash(disk)]` and `#[kash(redis)]`: what's specific to each store is in `disk` and `redis`,
//! the generated code they share in `common`.

mod common;
pub(crate) mod disk;
pub(crate) mod redis;
