//! The cached function: returns the cached value, or calls the original function and caches it

use super::{Store, gen_cache, gen_call_and_cache, gen_key, gen_returned, gen_use_trait};
use crate::common::gen_await;
use crate::common::macro_args::MacroArgs;
use proc_macro2::TokenStream;
use quote::quote;
use syn::ItemFn;

pub(super) fn gen_cache_fn(input: &ItemFn, args: &MacroArgs, store: &Store) -> TokenStream {
    let sig = &input.sig;
    let vis = &input.vis;
    let attrs = &input.attrs;
    let use_trait = gen_use_trait(store);
    let (_, key_expr) = gen_key(sig, args);
    let cache = gen_cache(sig, args, store);
    let store_await = gen_await(store.is_async);
    let returned = gen_returned(args);
    let call_and_cache = gen_call_and_cache(sig, args, store);

    let doc = format!("Caches the function [`{}`].", sig.ident);
    quote! {
        #[doc = #doc]
        #(#attrs)*
        #vis #sig {
            #use_trait
            let kash_key = #key_expr;
            let kash_cache = #cache;
            if let Some(kash_result) = kash_cache.get(&kash_key) #store_await ? {
                return #returned;
            }
            #call_and_cache
        }
    }
}
