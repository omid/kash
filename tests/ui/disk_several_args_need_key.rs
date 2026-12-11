use kash::{DiskCacheError, kash};

#[derive(Debug, Clone)]
struct E;

impl From<DiskCacheError> for E {
    fn from(_: DiskCacheError) -> Self {
        E
    }
}

#[kash(disk)]
fn add(a: u32, b: u32) -> Result<u32, E> {
    Ok(a + b)
}

fn main() {}
