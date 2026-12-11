//! Misuses of `#[kash]` that must fail to compile with a helpful message
#![cfg(all(feature = "disk_store", feature = "redis_store"))]

#[test]
fn compile_errors() {
    trybuild::TestCases::new().compile_fail("tests/ui/*.rs");
}
