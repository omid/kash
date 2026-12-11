//! `{fn}_prime_cache`: calls the original function and caches its value, cached or not

use super::{Store, gen_cache, gen_call_and_cache, gen_key, gen_use_trait};
use crate::common::macro_args::MacroArgs;
use crate::common::suffixed_ident;
use proc_macro2::TokenStream;
use quote::quote;
use syn::ItemFn;

pub(super) fn gen_prime_fn(input: &ItemFn, args: &MacroArgs, store: &Store) -> TokenStream {
    let sig = &input.sig;
    let fn_ident = &sig.ident;
    let vis = &input.vis;
    let attrs = &input.attrs;
    let use_trait = gen_use_trait(store);
    let (_, key_expr) = gen_key(sig, args);
    let cache = gen_cache(sig, args, store);
    let call_and_cache = gen_call_and_cache(sig, args, store);

    let mut prime_sig = sig.clone();
    prime_sig.ident = suffixed_ident(fn_ident, "prime_cache");
    let doc = format!("Primes the function [`{fn_ident}`].");
    quote! {
        #[doc = #doc]
        #[allow(dead_code)]
        #(#attrs)*
        #vis #prime_sig {
            #use_trait
            let kash_key = #key_expr;
            let kash_cache = #cache;
            #call_and_cache
        }
    }
}
