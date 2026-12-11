use kash::{RedisCacheError, kash};

#[derive(Debug, Clone)]
struct E;

impl From<RedisCacheError> for E {
    fn from(_: RedisCacheError) -> Self {
        E
    }
}

struct S;

impl S {
    // `self` doesn't count, the two other arguments do
    #[kash(redis, in_impl)]
    fn add(&self, a: u32, b: u32) -> Result<u32, E> {
        Ok(a + b)
    }
}

fn main() {}
