use super::{named_bundle, ungroup};
use proc_macro2::{Ident, TokenStream};
use quote::{format_ident, quote};
use syn::{
    Error, Expr, ExprPath, LitStr, PatType, Result, Token, Visibility, ext::IdentExt, parse::Parser,
};

pub(super) struct FlatPort {
    pub(super) view: TokenStream,
    pub(super) ports: TokenStream,
    pub(super) binding: TokenStream,
}

impl FlatPort {
    pub(super) fn parse(
        dsl: &Ident,
        data: &Expr,
        input: bool,
        ports: &Ident,
        used: &Ident,
    ) -> Result<Self> {
        let expected = "#[flatten] requires a named bundle! type";
        let Expr::Call(bundle) = ungroup(data) else {
            return Err(Error::new_spanned(data, expected));
        };
        let Expr::Path(ExprPath {
            path, qself: None, ..
        }) = &*bundle.func
        else {
            return Err(Error::new_spanned(data, expected));
        };
        if !named_bundle(&path.segments.last().unwrap().ident.unraw().to_string()) {
            return Err(Error::new_spanned(data, expected));
        }
        let args = &bundle.args;
        Ok(Self {
            view: quote!(#path<'a>),
            ports: quote! {
                for (name, flipped, ty) in #path::__layout(#args) {
                    assert!(#used.insert(name), "duplicate interface port name {name}");
                    if let ::core::option::Option::Some(ty) = ty {
                        #ports.push(if #input ^ flipped {
                            #dsl::Port::Input(name, ty)
                        } else {
                            #dsl::Port::Output(name, ty)
                        });
                    }
                }
            },
            binding: quote!(#path::__bind_ports(|name, _| source.optional_signal(name))),
        })
    }
}

#[derive(Default)]
pub(super) struct Bundle {
    layout: Vec<TokenStream>,
    bindings: Vec<TokenStream>,
    connections: Vec<TokenStream>,
}

impl Bundle {
    pub(super) fn push(
        &mut self,
        field: &Ident,
        external: &LitStr,
        ty: TokenStream,
        flipped: bool,
        when: Option<&Expr>,
    ) {
        let (dst, src) = if flipped {
            (quote!(source.#field), quote!(self.#field))
        } else {
            (quote!(self.#field), quote!(source.#field))
        };
        let (ty, binding, connect) = if let Some(condition) = when {
            (
                quote!(if #condition { ::core::option::Option::Some(#ty) } else { ::core::option::Option::None }),
                quote!(get(#external, #flipped).map(::core::convert::Into::into)),
                quote! {
                    match (#dst, #src) {
                        (::core::option::Option::Some(dest), ::core::option::Option::Some(src)) => pairs.push((dest.into(), src.into())),
                        (::core::option::Option::None, ::core::option::Option::None) => {}
                        _ => panic!("incompatible optional bundle field {}", #external),
                    }
                },
            )
        } else {
            (
                quote!(::core::option::Option::Some(#ty)),
                quote!(get(#external, #flipped).expect(concat!("missing port ", #external)).into()),
                quote!(pairs.push((#dst.into(), #src.into()));),
            )
        };
        self.layout.push(quote!((#external, #flipped, #ty)));
        self.bindings.push(quote!(#field: #binding));
        self.connections.push(connect);
    }

    pub(super) fn methods(
        &self,
        dsl: &Ident,
        vis: &Visibility,
        params: TokenStream,
    ) -> Result<TokenStream> {
        let Self {
            layout,
            bindings,
            connections,
        } = self;
        let count = layout.len();
        let args = syn::punctuated::Punctuated::<PatType, Token![,]>::parse_terminated
            .parse2(params.clone())?;
        let names: Vec<_> = args
            .iter()
            .enumerate()
            .map(|(i, arg)| match &*arg.pat {
                syn::Pat::Ident(pat) => pat.ident.clone(),
                _ => format_ident!("arg{i}"),
            })
            .collect();
        let types = args.iter().map(|arg| &arg.ty);
        Ok(quote! {
            #[doc(hidden)]
            #vis fn __layout(#params) -> [(&'static str, bool, ::core::option::Option<#dsl::Type>); #count] {
                [#(#layout),*]
            }

            #vis fn ty(#(#names: #types),*) -> #dsl::Type {
                let layout = Self::__layout(#(#names),*);
                let mut fields = ::std::vec::Vec::with_capacity(#count);
                for (name, flipped, ty) in layout {
                    if let ::core::option::Option::Some(ty) = ty {
                        fields.push(if flipped {
                            #dsl::Field::flipped(name, ty)
                        } else {
                            #dsl::Field::aligned(name, ty)
                        });
                    }
                }
                #dsl::Type::Bundle(fields)
            }

            #[doc(hidden)]
            #[track_caller]
            #vis fn __bind_ports(get: impl ::core::ops::Fn(&str, bool) -> ::core::option::Option<#dsl::Value<'a>>) -> Self {
                Self { #(#bindings),* }
            }

            #[track_caller]
            #vis fn bind_nexus(nexus: &impl #dsl::Nexus<'a>) -> Self {
                Self::__bind_ports(|name, flipped| {
                    if flipped { nexus.input(name) } else { nexus.output(name) }
                })
            }

            #[track_caller]
            #vis fn connect(&self, source: Self) {
                let mut pairs = ::std::vec::Vec::with_capacity(#count);
                #(#connections)*
                #dsl::Value::connect_all(&pairs);
            }
        })
    }
}
