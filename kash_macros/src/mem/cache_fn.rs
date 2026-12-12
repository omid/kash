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
    let lazy = |body: TokenStream| {
        if is_async {
            quote!(async { #body })
        } else {
            quote!(|| #body)
        }
    };
    // on a miss, moka coalesces the calls at once on the key: one runs the function, the others
    // wait for its value
    let miss = match (args.result, args.option) {
        (false, false) => {
            let init = lazy(function_call);
            quote!(#local_cache.entry(kash_key).or_insert_with(#init) #may_await .into_value())
        }
        (true, false) => {
            // moka would hand the error of the call others waited for to them too, which takes a
            // `Clone` error: the call keeps its error, and a caller whose wait ends in one calls the
            // function itself
            let kash_call = lazy(function_call);
            let run = if is_async {
                quote!(kash_call.await)
            } else {
                quote!(kash_call())
            };
            let init = lazy(quote! {
                match { let kash_call = kash_call.take()?; #run } {
                    Ok(value) => Some(value),
                    Err(error) => {
                        kash_error = Some(error);
                        None
                    }
                }
            });
            quote! {{
                let mut kash_call = Some(#kash_call);
                let mut kash_error = None;
                let kash_entry = #local_cache.entry(kash_key).or_optionally_insert_with(#init) #may_await;
                match (kash_entry, kash_error, kash_call) {
                    (Some(entry), _, _) => Ok(entry.into_value()),
                    (None, Some(error), _) => Err(error),
                    (None, None, Some(kash_call)) => #run,
                    (None, None, None) => unreachable!("moka gives no value only to a call that failed, or to a wait that did"),
                }
            }}
        }
        (false, true) => {
            let init = lazy(function_call);
            quote!(Some(#local_cache.entry(kash_key).or_optionally_insert_with(#init) #may_await ?.into_value()))
        }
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
                #miss
            }
        }
    }
}
