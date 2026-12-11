//! `{fn}_prime_cache`: calls the original function and caches its result, cached or not

use super::{gen_key, gen_wrap};
use crate::common::macro_args::MacroArgs;
use crate::common::{gen_await, gen_function_call, gen_local_cache, suffixed_ident};
use proc_macro2::TokenStream;
use quote::quote;
use syn::ItemFn;

pub(super) fn gen_prime_fn(input: &ItemFn, args: &MacroArgs) -> TokenStream {
    let sig = &input.sig;
    let fn_ident = &sig.ident;
    let vis = &input.vis;
    let attrs = &input.attrs;
    let local_cache = gen_local_cache(args, fn_ident);
    let may_await = gen_await(sig.asyncness.is_some());
    let (_, key_expr) = gen_key(sig, args);
    let function_call = gen_function_call(sig, args.in_impl);

    let insert_result = quote! { #local_cache.insert(kash_key, kash_result.clone()) #may_await; };
    let prime_insert = if args.result || args.option {
        let wrap = gen_wrap(args);
        quote! { if let #wrap(kash_result) = &kash_result { #insert_result } }
    } else {
        insert_result
    };

    let mut prime_sig = sig.clone();
    prime_sig.ident = suffixed_ident(fn_ident, "prime_cache");
    let doc = format!("Primes the function [`{fn_ident}`].");
    quote! {
        #[doc = #doc]
        #[allow(dead_code)]
        #(#attrs)*
        #vis #prime_sig {
            let kash_key = #key_expr;
            let kash_result = #function_call;
            #prime_insert
            kash_result
        }
    }
}
