pub mod macro_args;
pub mod no_cache_fn;

use crate::common::macro_args::{KeyArgs, MacroArgs};
use proc_macro2::{Ident, TokenStream};
use quote::{ToTokens, quote};
use std::ops::Deref;
use syn::punctuated::Punctuated;
use syn::token::Comma;
use syn::{
    Expr, FnArg, GenericArgument, Pat, PatIdent, PatType, PathArguments, Signature, Type, parse_str,
};

pub(super) fn gen_cache_ident(name: &Option<String>, fn_ident: &Ident) -> Ident {
    let name = name.clone().unwrap_or(fn_ident.to_string()).to_uppercase();
    Ident::new(&name, fn_ident.span())
}

/// `{fn_ident}_{suffix}`, e.g. `fib_no_cache`
pub(super) fn suffixed_ident(fn_ident: &Ident, suffix: &str) -> Ident {
    Ident::new(&format!("{fn_ident}_{suffix}"), fn_ident.span())
}

/// The cache static, or in an `impl` block, the call of the fn that holds it
pub(super) fn gen_local_cache(args: &MacroArgs, fn_ident: &Ident) -> TokenStream {
    if args.in_impl {
        let fn_cache_ident = suffixed_ident(fn_ident, "get_cache_ident");
        quote! { Self::#fn_cache_ident() }
    } else {
        let cache_ident = gen_cache_ident(&args.name, fn_ident);
        quote! { #cache_ident }
    }
}

/// The call of the original function, `{fn}_no_cache`
pub(super) fn gen_function_call(sig: &Signature, in_impl: bool) -> TokenStream {
    let call_prefix = if in_impl { quote!(Self::) } else { quote!() };
    let no_cache_fn_ident = suffixed_ident(&sig.ident, "no_cache");
    let (maybe_with_self_names, _) = get_input_names(&sig.inputs);
    let may_await = gen_await(sig.asyncness.is_some());
    quote! { #call_prefix #no_cache_fn_ident(#(#maybe_with_self_names),*) #may_await }
}

/// `.await`, if `is_async`
pub(super) fn gen_await(is_async: bool) -> TokenStream {
    if is_async { quote!(.await) } else { quote!() }
}

/// The signature of the generated functions, which pass the arguments on and key by them: an
/// argument the original binds with `_`, `ref x` or `x @ pat` gets a plain name to do that by
pub(super) fn bind_args(sig: &Signature) -> Signature {
    let mut sig = sig.clone();
    for (i, arg) in sig.inputs.iter_mut().enumerate() {
        let FnArg::Typed(arg) = arg else { continue };
        match &mut *arg.pat {
            Pat::Wild(_) => {
                *arg.pat = Pat::Ident(PatIdent {
                    attrs: Vec::new(),
                    by_ref: None,
                    mutability: None,
                    ident: Ident::new(&format!("kash_arg{i}"), proc_macro2::Span::call_site()),
                    subpat: None,
                });
            }
            Pat::Ident(ident) => {
                ident.by_ref = None;
                ident.subpat = None;
            }
            _ => {}
        }
    }
    sig
}

pub(super) fn parse_expr(expr: &str, what: &str) -> Expr {
    parse_str::<Expr>(expr).unwrap_or_else(|_| panic!("unable to parse {what}"))
}

/// `T` of `Wrapper<T, ..>`, e.g. the `Ok` type of a `Result`
pub(super) fn first_type_arg(ty: &Type) -> Option<&Type> {
    let Type::Path(path) = ty else { return None };
    let PathArguments::AngleBracketed(args) = &path.path.segments.last()?.arguments else {
        return None;
    };
    match args.args.first()? {
        GenericArgument::Type(ty) => Some(ty),
        _ => None,
    }
}

pub(super) fn match_pattern_type(pat_type: &PatType) -> Box<Pat> {
    match &pat_type.pat.deref() {
        Pat::Ident(pat_ident) => {
            if pat_ident.mutability.is_some() {
                let mut p = pat_ident.clone();
                p.mutability = None;
                Box::new(Pat::Ident(p))
            } else {
                Box::new(Pat::Ident(pat_ident.clone()))
            }
        }
        _ => pat_type.pat.clone(),
    }
}

// make the block that converts the inputs into the key type
pub(super) fn make_cache_key_type(
    key: &Option<KeyArgs>,
    input_tys: Vec<Type>,
    input_names: &Vec<TokenStream>,
) -> (TokenStream, TokenStream) {
    if let Some(key) = key {
        let key_ty = parse_str::<Type>(&key.ty).expect("unable to parse a cache key type");
        let key_expr = parse_str::<Expr>(&key.expr).expect("unable to parse key expr");

        (quote! {#key_ty}, quote! {#key_expr})
    } else {
        // `to_owned` also keys borrowed unsized arguments, e.g. a `&str` as a `String`
        let input_tys = input_tys
            .into_iter()
            .map(dereference_type)
            .map(|ty| quote! { <#ty as ::std::borrow::ToOwned>::Owned });
        (
            quote! {(#(#input_tys),*)},
            quote! {(#(#input_names.to_owned()),*)},
        )
    }
}

/// Convert a type `&T` into a type `T`.
///
/// If the input is a tuple, the elements are de-referenced.
///
/// Otherwise, the input is returned unchanged.
pub(super) fn dereference_type(ty: Type) -> Type {
    match ty {
        Type::Reference(r) => *r.elem,
        Type::Tuple(mut tt) => {
            tt.elems = tt
                .elems
                .iter()
                .map(|ty| dereference_type(ty.clone()))
                .collect();
            Type::Tuple(tt)
        }
        _ => ty,
    }
}

// if you define arguments as mutable, e.g.
// #[kash]
// fn mutable_args(mut a: i32, mut b: i32) -> (i32, i32) {
//     a += 1;
//     b += 1;
//     (a, b)
// }
// then we need to strip off the `mut` keyword from the
// variable identifiers, so we can refer to arguments `a` and `b`
// instead of `mut a` and `mut b`
pub(super) fn get_input_names(
    inputs: &Punctuated<FnArg, Comma>,
) -> (Vec<TokenStream>, Vec<TokenStream>) {
    let maybe_with_self_names = inputs
        .iter()
        .map(|input| match input {
            FnArg::Receiver(r) => r.self_token.to_token_stream(),
            FnArg::Typed(pat_type) => match_pattern_type(pat_type).to_token_stream(),
        })
        .collect();
    let without_self_names = inputs
        .iter()
        .filter_map(|input| match input {
            FnArg::Receiver(_) => None,
            FnArg::Typed(pat_type) => Some(match_pattern_type(pat_type).to_token_stream()),
        })
        .collect();
    (maybe_with_self_names, without_self_names)
}

// pull out the types of the function inputs, without `self`
pub(super) fn get_input_types(inputs: &Punctuated<FnArg, Comma>) -> Vec<Type> {
    inputs
        .iter()
        .filter_map(|input| match input {
            FnArg::Receiver(_) => None,
            FnArg::Typed(pat_type) => Some(*pat_type.ty.clone()),
        })
        .collect()
}
