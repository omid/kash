//! `#[kash(redis)]`: the redis store

use super::common::Store;
use crate::common::macro_args::MacroArgs;
use crate::common::{gen_await, gen_cache_ident, parse_expr};
use proc_macro2::{Ident, TokenStream};
use quote::{format_ident, quote};
use syn::{Block, ItemFn, parse_str};

pub(crate) fn kash(input: &ItemFn, args: &MacroArgs) -> proc_macro::TokenStream {
    let cache_ident = gen_cache_ident(&args.name, &input.sig.ident);
    let is_async = input.sig.asyncness.is_some();
    let ty = if is_async {
        format_ident!("AsyncRedisCache")
    } else {
        format_ident!("RedisCache")
    };
    let create = gen_create(args, &cache_ident, &ty, &gen_await(is_async));
    let store = Store {
        ty,
        is_async,
        create,
        build_error: quote!(::kash::stores::RedisCacheBuildError),
    };
    super::common::kash(input, args, &store)
}

fn gen_create(
    args: &MacroArgs,
    cache_ident: &Ident,
    store_ty: &Ident,
    may_await: &TokenStream,
) -> TokenStream {
    let redis = args.redis.as_ref().expect("We are in the redis section");
    let ttl = args.ttl.as_deref().map_or_else(
        || quote!(None),
        |ttl| {
            let ttl = parse_expr(ttl, "ttl");
            quote!(Some(#ttl))
        },
    );
    // the module path keeps same-named functions of different modules apart, and the `:` keeps
    // `FN` + `15` apart from `FN1` + `5`
    let prefix = redis.prefix_block.clone().unwrap_or_else(|| {
        if args.name.is_some() {
            format!("{{ \"{cache_ident}:\" }}")
        } else {
            format!("{{ concat!(module_path!(), \"::{cache_ident}:\") }}")
        }
    });
    let prefix = parse_str::<Block>(&prefix).expect("unable to parse prefix_block");
    quote! {
        ::kash::#store_ty::new(#prefix, #ttl).build() #may_await
    }
}
