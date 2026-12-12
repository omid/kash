//! The static that holds the cache

use super::{Store, gen_key};
use crate::common::macro_args::MacroArgs;
use crate::common::{first_type_arg, gen_cache_ident, suffixed_ident};
use proc_macro2::TokenStream;
use quote::quote;
use syn::{ItemFn, ReturnType};

/// The cache static, or in an `impl` block, the fn that holds it
pub(super) fn gen_cache_static(input: &ItemFn, args: &MacroArgs, store: &Store) -> TokenStream {
    let sig = &input.sig;
    let fn_ident = &sig.ident;
    let vis = &input.vis;
    let cache_ident = gen_cache_ident(&args.name, fn_ident);
    let fn_cache_ident = suffixed_ident(fn_ident, "get_cache_ident");
    let (key_ty, _) = gen_key(sig, args);
    let value_ty = gen_cache_value_type(args.option, &sig.output);
    let store_ty = &store.ty;
    let cache_ty = quote!(::kash::#store_ty<#key_ty, #value_ty>);

    // the cache is created on first use, and when that fails (e.g. the store is unreachable), on
    // the next use again: a sync one on first access, an async one on its first await
    let (cell, cell_init) = if sig.asyncness.is_some() {
        (
            quote!(::kash::async_sync::OnceCell<#cache_ty>),
            quote!(::kash::async_sync::OnceCell::const_new()),
        )
    } else {
        let cache_create = &store.create;
        let build_error = &store.build_error;
        (
            quote!(::kash::RetryLazy<#cache_ty, #build_error>),
            quote!(::kash::RetryLazy::new(|| #cache_create)),
        )
    };
    let cache_static = quote! { static #cache_ident: #cell = #cell_init; };
    let cache_static = if args.in_impl {
        quote! { #vis fn #fn_cache_ident() -> &'static #cell { #cache_static &#cache_ident } }
    } else {
        quote! { #vis #cache_static }
    };

    let doc = format!("Kash static for the [`{fn_ident}`] function.");
    quote! {
        #[doc = #doc]
        #cache_static
    }
}

/// The cached value: `T` of `Result<T, E>`, or with `option`, of `Result<Option<T>, E>`
fn gen_cache_value_type(option: bool, output: &ReturnType) -> TokenStream {
    let ReturnType::Type(_, ret) = output else {
        panic!("Should return a Result")
    };
    let ok_ty = first_type_arg(ret).expect("Function return type is too complex");
    let value_ty = if option {
        first_type_arg(ok_ty)
            .expect("Function return type has no inner type, you should remove `option`")
    } else {
        ok_ty
    };
    quote! {#value_ty}
}
