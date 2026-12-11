use kash::kash;

#[kash(disk)]
fn not_a_result(n: u32) -> u32 {
    n
}

#[kash(redis)]
fn returns_nothing(_n: u32) {}

fn main() {}
