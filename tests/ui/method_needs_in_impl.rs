use kash::kash;

struct Counter;

impl Counter {
    #[kash]
    fn add(&self, n: u32) -> u32 {
        n
    }
}

fn main() {}
