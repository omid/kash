//! The default ttl methods of the store traits
#![allow(clippy::unwrap_used, clippy::unused_async)]

use kash::IOKash;

struct NoTtl;

impl IOKash<u32, u32> for NoTtl {
    type Error = ();
    fn get(&self, _: &u32) -> Result<Option<u32>, ()> {
        Ok(None)
    }
    fn set(&self, _: u32, _: u32) -> Result<Option<u32>, ()> {
        Ok(None)
    }
    fn remove(&self, _: &u32) -> Result<Option<u32>, ()> {
        Ok(None)
    }
    fn clear(&self) -> Result<(), ()> {
        Ok(())
    }
}

#[test]
fn default_ttl_methods_are_noops() {
    let mut c = NoTtl;
    assert_eq!(c.ttl(), None);
    assert_eq!(c.set_ttl(5), None);
    assert_eq!(c.ttl(), None);
    assert_eq!(c.unset_ttl(), None);
    assert_eq!(c.set(1, 1), Ok(None));
    assert_eq!(c.get(&1), Ok(None));
    assert_eq!(c.remove(&1), Ok(None));
    assert_eq!(c.clear(), Ok(()));
}

#[cfg(feature = "async")]
mod async_trait_defaults {
    use kash::IOKashAsync;

    struct NoTtl;

    #[async_trait::async_trait]
    impl IOKashAsync<u32, u32> for NoTtl {
        type Error = ();
        async fn get(&self, _: &u32) -> Result<Option<u32>, ()> {
            Ok(None)
        }
        async fn set(&self, _: u32, _: u32) -> Result<Option<u32>, ()> {
            Ok(None)
        }
        async fn remove(&self, _: &u32) -> Result<Option<u32>, ()> {
            Ok(None)
        }
        async fn clear(&self) -> Result<(), ()> {
            Ok(())
        }
    }

    #[tokio::test]
    async fn default_ttl_methods_are_noops() {
        let mut c = NoTtl;
        assert_eq!(c.ttl(), None);
        assert_eq!(c.set_ttl(5), None);
        assert_eq!(c.ttl(), None);
        assert_eq!(c.unset_ttl(), None);
        assert_eq!(c.set(1, 1).await, Ok(None));
        assert_eq!(c.get(&1).await, Ok(None));
        assert_eq!(c.remove(&1).await, Ok(None));
        assert_eq!(c.clear().await, Ok(()));
    }
}
