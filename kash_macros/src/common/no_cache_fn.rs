use crate::common::suffixed_ident;
use proc_macro2::TokenStream;
use quote::quote;
use syn::ItemFn;

/// The original function, renamed to `{fn}_no_cache`
pub(crate) fn gen_no_cache_fn(input: &ItemFn) -> TokenStream {
    let mut no_cache_fn = input.clone();
    no_cache_fn.sig.ident = suffixed_ident(&input.sig.ident, "no_cache");
    let doc = format!("Origin of the function [`{}`].", no_cache_fn.sig.ident);
    quote! {
        #[doc = #doc]
        #no_cache_fn
    }
}
