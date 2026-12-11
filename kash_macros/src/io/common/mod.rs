//! The generated code of every io store; what's specific to a store comes in a [`Store`]

mod cache_fn;
mod prime_fn;
mod ty;

use crate::common::macro_args::{KeyArgs, MacroArgs};
use crate::common::no_cache_fn::gen_no_cache_fn;
use crate::common::{
    gen_await, gen_function_call, gen_local_cache, get_input_names, get_input_types,
    make_cache_key_type,
};
use proc_macro2::{Ident, TokenStream};
use quote::quote;
use syn::{ItemFn, Signature, Type, parse_str};

/// What the generated code needs to know about a store
pub(super) struct Store {
    /// The store's type in `kash`
    pub(super) ty: Ident,
    /// Whether the store's calls are awaited
    pub(super) is_async: bool,
    /// The expression that creates the store, a `Result`
    pub(super) create: TokenStream,
    /// The error creating the store fails with
    pub(super) build_error: TokenStream,
}

pub(super) fn kash(input: &ItemFn, args: &MacroArgs, store: &Store) -> proc_macro::TokenStream {
    let cache_static = ty::gen_cache_static(input, args, store);
    let no_cache_fn = gen_no_cache_fn(input);
    let prime_fn = prime_fn::gen_prime_fn(input, args, store);
    let cache_fn = cache_fn::gen_cache_fn(input, args, store);
    quote! {
        #cache_static
        #no_cache_fn
        #prime_fn
        #cache_fn
    }
    .into()
}

/// The key's type, and the expression that builds it from the arguments
fn gen_key(sig: &Signature, args: &MacroArgs) -> (TokenStream, TokenStream) {
    let (_, without_self_names) = get_input_names(&sig.inputs);
    make_io_cache_key_type(&args.key, get_input_types(&sig.inputs), &without_self_names)
}

// io stores take a custom key type as written, and need a string-like key, which `()` is not
fn make_io_cache_key_type(
    key: &Option<KeyArgs>,
    input_tys: Vec<Type>,
    input_names: &Vec<TokenStream>,
) -> (TokenStream, TokenStream) {
    match key {
        Some(KeyArgs { ty, .. }) => {
            let ty = parse_str::<Type>(ty).expect("unable to parse a cache key type");
            let (_, key_expr) = make_cache_key_type(key, input_tys, input_names);
            (quote! { #ty }, key_expr)
        }
        None if input_tys.is_empty() => (quote! { &'static str }, quote! { "" }),
        None => make_cache_key_type(key, input_tys, input_names),
    }
}

/// The `use` of the trait with the store's methods
fn gen_use_trait(store: &Store) -> TokenStream {
    if store.is_async {
        quote!(
            use kash::IOKashAsync;
        )
    } else {
        quote!(
            use kash::IOKash;
        )
    }
}

/// Gets `kash_cache`, which is created on first use, and when that fails (e.g. the store is
/// unreachable), on the next use again. A cache that can't be created doesn't fail the function:
/// it runs uncached.
fn gen_get_cache(sig: &Signature, args: &MacroArgs, store: &Store) -> TokenStream {
    let local_cache = gen_local_cache(args, &sig.ident);
    let cache = if sig.asyncness.is_some() {
        let cache_create = &store.create;
        quote!(#local_cache.get_or_try_init(|| async { #cache_create }).await)
    } else {
        quote!(#local_cache.get())
    };
    let function_call = gen_function_call(sig, args.in_impl);
    quote! {
        let Ok(kash_cache) = #cache else {
            return #function_call;
        };
    }
}

/// A cached value, as the function returns it
fn gen_returned(args: &MacroArgs) -> TokenStream {
    if args.option {
        quote!(Ok(Some(kash_result)))
    } else {
        quote!(Ok(kash_result))
    }
}

/// Calls the original function, caches its value if it returns one, and returns its result
fn gen_call_and_cache(sig: &Signature, args: &MacroArgs, store: &Store) -> TokenStream {
    let function_call = gen_function_call(sig, args.in_impl);
    let returned = gen_returned(args);
    let store_await = gen_await(store.is_async);
    quote! {
        let kash_result = #function_call;
        if let #returned = &kash_result {
            // a store that fails to save the value doesn't fail the function
            let _ = kash_cache.set(kash_key, kash_result.clone()) #store_await;
        }
        kash_result
    }
}
