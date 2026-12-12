//! `#[kash(disk)]`: the disk store

use super::common::Store;
use crate::common::macro_args::MacroArgs;
use crate::common::{gen_cache_ident, parse_expr};
use proc_macro2::{Ident, TokenStream};
use quote::{format_ident, quote};
use syn::ItemFn;

pub(crate) fn kash(input: &ItemFn, args: &MacroArgs) -> proc_macro::TokenStream {
    let cache_ident = gen_cache_ident(&args.name, &input.sig.ident);
    let store = Store {
        ty: format_ident!("DiskCache"),
        // redb is sync
        is_async: false,
        create: gen_create(args, &cache_ident),
        build_error: quote!(::kash::stores::DiskCacheBuildError),
    };
    super::common::kash(input, args, &store)
}

fn gen_create(args: &MacroArgs, cache_ident: &Ident) -> TokenStream {
    let disk = args.disk.as_ref().expect("We are in the disk section");
    let cache_name = cache_ident.to_string();
    // the module path keeps same-named functions of different modules apart; `.` is valid in
    // file names everywhere, `:` isn't
    let cache_name = if args.name.is_some() {
        quote!(#cache_name)
    } else {
        quote!(&concat!(module_path!(), "::", #cache_name).replace("::", "."))
    };
    let sync = disk.sync_to_disk_on_cache_change;
    let ttl = args.ttl.as_deref().map(|ttl| {
        let ttl = parse_expr(ttl, "ttl");
        quote!(.set_ttl(#ttl))
    });
    let flush_every_ms = disk.flush_every_ms.as_deref().map(|ms| {
        let ms = parse_expr(ms, "flush_every_ms");
        quote!(.set_flush_every_ms(#ms))
    });
    let connection_config = disk.connection_config.as_deref().map(|config| {
        let config = parse_expr(config, "connection_config block");
        quote!(.set_connection_config(#config))
    });
    let dir = disk
        .dir
        .as_ref()
        .map(|dir| quote!(.set_disk_directory(#dir)));
    quote! {
        ::kash::DiskCache::new(#cache_name)
            .set_sync_to_disk_on_cache_change(#sync)
            #ttl #flush_every_ms #connection_config #dir
            .build()
    }
}
