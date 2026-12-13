use super::{first_type_arg, get_input_types};
use darling::{FromMeta, ast::NestedMeta};
use proc_macro::TokenStream;
use quote::quote;
use syn::{FnArg, ItemFn, ReturnType, Type};

#[derive(FromMeta, Clone, Debug)]
#[darling(and_then = "Self::init_validate")]
pub struct MacroArgs {
    #[darling(default)]
    pub name: Option<String>,
    #[darling(default)]
    pub ttl: Option<String>,
    #[darling(default)]
    pub key: Option<KeyArgs>,
    #[darling(default)]
    pub result: bool,
    #[darling(default)]
    pub option: bool,
    #[darling(default)]
    pub in_impl: bool,

    #[darling(default)]
    pub size: Option<String>,
    #[darling(default)]
    pub eviction_policy: Option<EvictionPolicy>,

    #[darling(default)]
    pub disk: Option<DiskArgs>,
    #[darling(default)]
    pub redis: Option<RedisArgs>,
}

#[derive(Default, Clone, Debug, FromMeta, Copy)]
pub enum EvictionPolicy {
    #[default]
    Lfu,
    Lru,
}

/// `redis` or `redis(...)`
#[derive(Clone, Debug, Default, FromMeta)]
#[darling(default, from_word = || Ok(Default::default()))]
pub struct RedisArgs {
    pub prefix_block: Option<String>,
}

/// `disk` or `disk(...)`
#[derive(Clone, Debug, Default, FromMeta)]
#[darling(default, from_word = || Ok(Default::default()))]
pub struct DiskArgs {
    pub connection_config: Option<String>,
    pub sync_to_disk_on_cache_change: bool,
    pub flush_every_ms: Option<String>,
    pub dir: Option<String>,
}

#[derive(Clone, Debug, FromMeta)]
pub struct KeyArgs {
    pub ty: String,
    pub expr: String,
}

impl MacroArgs {
    pub fn try_from(args: TokenStream) -> darling::Result<Self> {
        Self::from_list(&NestedMeta::parse_meta_list(args.into())?)
    }

    pub fn init_validate(self) -> darling::Result<Self> {
        let mut acc = darling::Error::accumulator();

        if self.disk.is_some() && self.redis.is_some() {
            acc.push(darling::Error::custom(
                "`disk` and `redis` are mutually exclusive",
            ));
        }

        if self.result && self.option {
            acc.push(darling::Error::custom(
                "the `result` and `option` attributes are mutually exclusive",
            ));
        }

        if self.disk.is_some() && cfg!(not(feature = "disk_store")) {
            acc.push(darling::Error::custom(
                "you are using `disk` caching, but forgot to enable `disk_store` feature",
            ));
        }

        if self.redis.is_some() && cfg!(not(feature = "redis_store")) {
            acc.push(darling::Error::custom(
                "you are using `redis` caching, but forgot to enable `redis_store` feature",
            ));
        }

        acc.finish_with(self)
    }

    pub fn validate(&self, input: &ItemFn) -> darling::Result<()> {
        let mut acc = darling::Error::accumulator();

        let takes_self = input
            .sig
            .inputs
            .iter()
            .any(|arg| matches!(arg, FnArg::Receiver(_)));
        if takes_self && !self.in_impl {
            acc.push(darling::Error::custom(
                "methods taking `self` need `in_impl`, e.g. `#[kash(in_impl)]`",
            ));
        }

        if self.disk.is_some() || self.redis.is_some() {
            if self.size.is_some() || self.eviction_policy.is_some() {
                acc.push(darling::Error::custom(
                    "`size` and `eviction_policy` are not supported for `disk` and `redis` caches",
                ));
            }

            if self.key.is_none() && get_input_types(&input.sig.inputs).len() > 1 {
                acc.push(darling::Error::custom(
                    "`disk` and `redis` caches need a `key` when the function has more than one argument, \
                     e.g. `key(ty = \"String\", expr = r#\"format!(\"{a}/{b}\")\"#)`; \
                     make sure two different argument lists can't build the same key",
                ));
            }

            let output = match &input.sig.output {
                ReturnType::Default => None,
                ReturnType::Type(_, ty) => Some(&**ty),
            };
            let is_result = output.is_some_and(|ty| {
                matches!(ty, Type::Path(path) if path.path.segments.last().is_some_and(|last| last.ident == "Result"))
                    && first_type_arg(ty).is_some()
            });
            if !is_result {
                let found = output.map_or_else(|| "()".into(), |ty| quote!(#ty).to_string());
                acc.push(darling::Error::custom(format!(
                    "`disk` and `redis` caches must return `Result`, found `{}`",
                    found.replace(' ', "")
                )));
            }
        }

        acc.finish_with(())
    }
}
