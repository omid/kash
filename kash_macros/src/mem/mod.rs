//! `#[kash]`: in-memory caches, backed by moka.

mod cache_fn;
mod prime_fn;
mod ty;

use crate::common::macro_args::MacroArgs;
use crate::common::no_cache_fn::gen_no_cache_fn;
use crate::common::{bind_args, get_input_names, get_input_types, make_cache_key_type};
use proc_macro::TokenStream;
use proc_macro2::TokenStream as TokenStream2;
use quote::quote;
use syn::{ItemFn, Signature};

pub(super) fn kash(input: &ItemFn, args: &MacroArgs) -> TokenStream {
    let no_cache_fn = gen_no_cache_fn(input);
    // the generated fns take the original's arguments by name: see `bind_args`
    let input = &ItemFn {
        sig: bind_args(&input.sig),
        ..input.clone()
    };
    let cache_static = ty::gen_cache_static(input, args);
    let prime_fn = prime_fn::gen_prime_fn(input, args);
    let cache_fn = cache_fn::gen_cache_fn(input, args);
    quote! {
        #cache_static
        #no_cache_fn
        #prime_fn
        #cache_fn
    }
    .into()
}

/// The key's type, and the expression that builds it from the arguments
fn gen_key(sig: &Signature, args: &MacroArgs) -> (TokenStream2, TokenStream2) {
    let (_, without_self_names) = get_input_names(&sig.inputs);
    make_cache_key_type(&args.key, get_input_types(&sig.inputs), &without_self_names)
}

/// What a cached value is returned in: `Ok` with `result`, `Some` with `option`
fn gen_wrap(args: &MacroArgs) -> TokenStream2 {
    if args.result {
        quote!(Ok)
    } else if args.option {
        quote!(Some)
    } else {
        quote!()
    }
}
