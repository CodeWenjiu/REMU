#[cfg(feature = "nzea")]
remu_macro::mod_prv!(nzea);

use proc_macro::TokenStream;
use quote::quote;
#[cfg(feature = "nzea")]
use syn::parse::Parser;
use syn::{Ident, ItemFn, parse_macro_input};

#[cfg(feature = "nzea")]
#[proc_macro_attribute]
pub fn named(args: TokenStream, item: TokenStream) -> TokenStream {
    parse_macro_input!(args as syn::parse::Nothing);
    nzea::named::expand(parse_macro_input!(item as ItemFn)).into()
}

#[cfg(feature = "nzea")]
#[proc_macro]
pub fn __link(input: TokenStream) -> TokenStream {
    nzea::link::expand
        .parse(input)
        .unwrap_or_else(syn::Error::into_compile_error)
        .into()
}

#[cfg(feature = "nzea")]
#[proc_macro]
pub fn __declare(input: TokenStream) -> TokenStream {
    nzea::declare
        .parse(input)
        .unwrap_or_else(syn::Error::into_compile_error)
        .into()
}

#[proc_macro_attribute]
pub fn entry(_attr: TokenStream, item: TokenStream) -> TokenStream {
    let f = parse_macro_input!(item as ItemFn);
    let inner_ident = f.sig.ident.clone();
    let inner = Ident::new("__remu_app_main", inner_ident.span());
    // Rename the user's `fn main` so the generated per-platform entries can
    // call it (Rust forbids two `fn main` in one crate).
    let mut inner_fn = f;
    inner_fn.sig.ident = inner.clone();

    quote! {
        // The user's `fn main` body: defined once, called by every platform
        // entry below (bare-metal via riscv_rt, rcore via `_start`'s `call
        // main`, host via the std `main`).
        #inner_fn

        #[cfg(target_os = "none")]
        #[::remu_hal::rt_entry]
        fn main() -> ! {
            #inner()
        }

        #[cfg(target_os = "rcore")]
        #[unsafe(no_mangle)]
        extern "C" fn main() -> i32 {
            #inner()
        }

        #[cfg(any(unix, windows))]
        fn main() {
            #inner()
        }
    }
    .into()
}
