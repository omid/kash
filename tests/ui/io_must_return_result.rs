use kash::kash;

#[kash(disk)]
fn not_a_result(n: u32) -> u32 {
    n
}

#[kash(redis)]
fn returns_nothing(_n: u32) {}

#[kash(disk)]
fn an_option(n: u32) -> Option<u32> {
    Some(n)
}

fn main() {}
