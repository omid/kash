//! The static that holds the cache

use super::gen_key;
use crate::common::macro_args::{EvictionPolicy, MacroArgs};
use crate::common::{first_type_arg, gen_cache_ident, parse_expr, suffixed_ident};
use proc_macro2::TokenStream;
use quote::quote;
use syn::{ItemFn, ReturnType};

/// The cache static, or in an `impl` block, the fn that holds it
pub(super) fn gen_cache_static(input: &ItemFn, args: &MacroArgs) -> TokenStream {
    let sig = &input.sig;
    let fn_ident = &sig.ident;
    let vis = &input.vis;
    let cache_ident = gen_cache_ident(&args.name, fn_ident);
    let fn_cache_ident = suffixed_ident(fn_ident, "get_cache_ident");
    let moka_ty = if sig.asyncness.is_some() {
        quote!(::kash::moka::future::Cache)
    } else {
        quote!(::kash::moka::sync::Cache)
    };
    let (key_ty, _) = gen_key(sig, args);
    let value_ty = gen_cache_value_type(args.result || args.option, &sig.output);
    let cache_ty = quote!(#moka_ty<#key_ty, #value_ty>);

    let size = args.size.as_deref().map(|size| {
        let size = parse_expr(size, "size");
        quote!(.max_capacity(#size))
    });
    let ttl = args.ttl.as_deref().map(|ttl| {
        let ttl = parse_expr(ttl, "ttl");
        // moka refuses a ttl over 1000 years, which is as good as forever
        quote!(.time_to_live(::core::cmp::min(
            ::core::time::Duration::from_secs(#ttl),
            ::core::time::Duration::from_secs(1_000 * 365 * 24 * 3600),
        )))
    });
    let name = args.name.as_ref().map(|name| quote!(.name(#name)));
    let policy = match args.eviction_policy.unwrap_or_default() {
        EvictionPolicy::Lfu => quote!(tiny_lfu),
        EvictionPolicy::Lru => quote!(lru),
    };
    let cache_static = quote! {
        static #cache_ident: ::kash::once_cell::sync::Lazy<#cache_ty> = ::kash::once_cell::sync::Lazy::new(|| {
            #moka_ty::builder()
                #size
                #ttl
                #name
                .eviction_policy(::kash::moka::policy::EvictionPolicy::#policy())
                .build()
        });
    };
    let generics = &sig.generics;
    let cache_static = if args.in_impl {
        quote! {
            #vis fn #fn_cache_ident #generics () -> &'static ::kash::once_cell::sync::Lazy<#cache_ty> {
                #cache_static
                &#cache_ident
            }
        }
    } else {
        quote! { #vis #cache_static }
    };

    let doc = format!("Kash static for the [`{fn_ident}`] function.");
    quote! {
        #[doc = #doc]
        #cache_static
    }
}

/// The cached value: the return type, or with `result`/`option`, its `T`
fn gen_cache_value_type(unwrap: bool, output: &ReturnType) -> TokenStream {
    match output {
        ReturnType::Default if unwrap => {
            panic!("Function must return something for `result` or `option` attributes")
        }
        ReturnType::Default => quote! {()},
        ReturnType::Type(_, ty) if unwrap => {
            let inner = first_type_arg(ty).expect(
                "Function return type has no inner type, you should remove `result` or `option`",
            );
            quote! {#inner}
        }
        ReturnType::Type(_, ty) => quote! {#ty},
    }
}
