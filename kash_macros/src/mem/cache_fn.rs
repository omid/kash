//! The cached function: returns the cached value, or calls the original function and caches it

use super::{gen_key, gen_wrap};
use crate::common::macro_args::MacroArgs;
use crate::common::{gen_await, gen_function_call, gen_local_cache};
use proc_macro2::TokenStream;
use quote::quote;
use syn::ItemFn;

pub(super) fn gen_cache_fn(input: &ItemFn, args: &MacroArgs) -> TokenStream {
    let sig = &input.sig;
    let fn_ident = &sig.ident;
    let vis = &input.vis;
    let attrs = &input.attrs;
    let is_async = sig.asyncness.is_some();
    let local_cache = gen_local_cache(args, fn_ident);
    let may_await = gen_await(is_async);
    let (_, key_expr) = gen_key(sig, args);
    let function_call = gen_function_call(sig, args.in_impl);

    // moka's sync cache takes a closure here, the future cache takes a future
    let lazy_call = if is_async {
        quote!(async { #function_call })
    } else {
        quote!(|| #function_call)
    };
    // how the result is inserted on a miss
    let (insert, may_return) = match (args.result, args.option) {
        (false, false) => (quote!(.or_insert(#function_call)), quote!()),
        (true, false) => (quote!(.or_insert(#function_call?)), quote!()),
        (false, true) => (quote!(.or_optionally_insert_with(#lazy_call)), quote!(?)),
        (true, true) => {
            unreachable!("All errors should be handled in the `MacroArgs` validation methods")
        }
    };
    let wrap = gen_wrap(args);

    let doc = format!("Caches the function [`{fn_ident}`].");
    quote! {
        #[doc = #doc]
        #(#attrs)*
        #vis #sig {
            let kash_key = #key_expr;
            if let Some(val) = #local_cache.get(&kash_key) #may_await {
                #wrap(val)
            } else {
                #wrap(#local_cache.entry(kash_key) #insert #may_await #may_return .into_value())
            }
        }
    }
}
