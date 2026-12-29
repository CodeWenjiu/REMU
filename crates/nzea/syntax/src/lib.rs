mod flatten;
mod link;
mod named;
mod ports;

use ports::DomainFields;
use proc_macro2::{Ident, TokenStream};
use quote::{format_ident, quote};
use syn::{
    Attribute, Error, Expr, ExprCall, ExprPath, LitStr, PatType, Result, Token, Visibility, braced,
    ext::IdentExt,
    parenthesized,
    parse::{ParseStream, Parser},
    visit_mut::{self, VisitMut},
};

#[proc_macro_attribute]
pub fn named(
    args: proc_macro::TokenStream,
    item: proc_macro::TokenStream,
) -> proc_macro::TokenStream {
    syn::parse_macro_input!(args as syn::parse::Nothing);
    named::expand(syn::parse_macro_input!(item as syn::ItemFn)).into()
}

#[proc_macro]
pub fn __link(input: proc_macro::TokenStream) -> proc_macro::TokenStream {
    link::expand
        .parse(input)
        .unwrap_or_else(Error::into_compile_error)
        .into()
}

#[proc_macro]
pub fn __declare(input: proc_macro::TokenStream) -> proc_macro::TokenStream {
    declare
        .parse(input)
        .unwrap_or_else(Error::into_compile_error)
        .into()
}

struct Shape {
    ty: TokenStream,
    view: TokenStream,
}

fn payload(call: &ExprCall) -> Result<&Expr> {
    if call.args.len() != 1 {
        return Err(Error::new_spanned(call, "expected one payload type"));
    }
    Ok(&call.args[0])
}

fn ungroup(mut expr: &Expr) -> &Expr {
    while let Expr::Group(group) = expr {
        expr = &group.expr;
    }
    expr
}

fn named_bundle(name: &str) -> bool {
    name.starts_with(char::is_uppercase)
        && !matches!(
            name,
            "Valid" | "Decoupled" | "Flipped" | "Raw" | "UInt" | "SInt" | "Bundle" | "Vector"
        )
}

fn shape(dsl: &Ident, expr: &Expr) -> Result<Shape> {
    let raw = |ty: &Expr| Shape {
        ty: quote!(#ty),
        view: quote!(#dsl::Value<'a>),
    };
    let expr = ungroup(expr);
    let Expr::Call(call) = expr else {
        return Ok(raw(expr));
    };
    let Expr::Path(ExprPath {
        path, qself: None, ..
    }) = &*call.func
    else {
        return Ok(raw(expr));
    };
    let name = path.segments.last().unwrap().ident.unraw();
    let args = &call.args;
    let (ty, fields) = match name.to_string().as_str() {
        "Valid" | "Decoupled" => {
            let Shape { ty, view } = shape(dsl, payload(call)?)?;
            let wrap = if name == "Valid" {
                quote!(valid)
            } else {
                quote!(decoupled)
            };
            (quote!(#dsl::#wrap(#ty)), quote!(#dsl::#name<'a, #view>))
        }
        "Flipped" => return Err(Error::new_spanned(expr, "Flipped must wrap a bundle field")),
        "Raw" => return Ok(raw(payload(call)?)),
        id if named_bundle(id) => (quote!(#path::ty(#args)), quote!(#path<'a>)),
        _ => return Ok(raw(expr)),
    };
    Ok(Shape {
        ty,
        view: quote!(#dsl::BundleView<'a, #fields>),
    })
}

fn member(interface: bool, data: &Expr, domain_port: bool) -> Result<(bool, &Expr)> {
    let data = ungroup(data);
    if interface {
        let expected = "expected Input(...) or Output(...)";
        let Expr::Call(call) = data else {
            return Err(Error::new_spanned(data, expected));
        };
        let Expr::Path(dir) = &*call.func else {
            return Err(Error::new_spanned(&call.func, expected));
        };
        if !dir.path.is_ident("Input") && !dir.path.is_ident("Output") {
            return Err(Error::new_spanned(dir, expected));
        }
        if domain_port && !dir.path.is_ident("Input") {
            return Err(Error::new_spanned(
                dir,
                "clock and reset ports must be inputs",
            ));
        }
        return Ok((dir.path.is_ident("Input"), payload(call)?));
    }
    if let Expr::Call(call) = data
        && matches!(&*call.func, Expr::Path(p) if p.path.is_ident("Flipped"))
    {
        return Ok((true, payload(call)?));
    }
    Ok((false, data))
}

struct ParameterLifetime;

impl VisitMut for ParameterLifetime {
    fn visit_type_reference_mut(&mut self, ty: &mut syn::TypeReference) {
        ty.lifetime.get_or_insert_with(|| syn::parse_quote!('a));
        visit_mut::visit_type_reference_mut(self, ty);
    }

    fn visit_lifetime_mut(&mut self, lifetime: &mut syn::Lifetime) {
        if lifetime.ident == "_" {
            *lifetime = syn::parse_quote!('a);
        }
    }
}

fn interface_impl(
    dsl: &Ident,
    name: &Ident,
    params: TokenStream,
    domain: DomainFields,
) -> Result<TokenStream> {
    let domain_ports = domain.method(dsl)?;
    let args =
        syn::punctuated::Punctuated::<PatType, Token![,]>::parse_terminated.parse2(params)?;
    let types: Vec<_> = args
        .into_iter()
        .map(|mut arg| {
            ParameterLifetime.visit_type_mut(&mut arg.ty);
            arg.ty
        })
        .collect();
    let names: Vec<_> = (0..types.len()).map(|i| format_ident!("arg{i}")).collect();
    let (parameters, pattern) = if types.len() == 1 {
        (quote!(#(#types)*), quote!(#(#names)*))
    } else {
        (quote!((#(#types),*)), quote!((#(#names),*)))
    };
    Ok(quote! {
        impl<'a> #dsl::Interface<'a> for #name<'a> {
            type Parameters = #parameters;

            #domain_ports

            fn ports(#pattern: Self::Parameters) -> ::std::vec::Vec<#dsl::Port<'static>> {
                Self::ports(#(#names),*)
            }

            #[track_caller]
            fn bind(source: &'a #dsl::Circuit) -> Self {
                Self::bind(source)
            }

            #[track_caller]
            fn instance(source: &#dsl::Instance<'a>) -> Self {
                Self::instance(source)
            }
        }
    })
}

fn declare(input: ParseStream) -> Result<TokenStream> {
    let dsl = input.call(Ident::parse_any)?;
    let kind: Ident = input.parse()?;
    let interface = kind == "interface";
    let vis: Visibility = input.parse()?;
    input.parse::<Token![struct]>()?;
    let name: Ident = input.parse()?;
    let params;
    parenthesized!(params in input);
    let params: TokenStream = params.parse()?;
    let body;
    braced!(body in input);

    let mut fields = Vec::new();
    let mut ports = Vec::new();
    let mut bindings = Vec::new();
    let mut port_names = std::collections::HashSet::new();
    let mut domain = DomainFields::default();
    let mut bundle = flatten::Bundle::default();
    let mut has_flatten = false;
    let used = Ident::new("used", proc_macro2::Span::mixed_site());
    let port_list = Ident::new("ports", proc_macro2::Span::mixed_site());
    let (projection, optional_projection) = if interface {
        (quote!(signal), quote!(optional_signal))
    } else {
        (quote!(field), quote!(optional_field))
    };
    while !body.is_empty() {
        let attrs = body.call(Attribute::parse_outer)?;
        let field: Ident = body.parse()?;
        let mut flattened = false;
        let when = match attrs.as_slice() {
            [] => None,
            [attr] if attr.path().is_ident("when") => Some(attr.parse_args::<Expr>()?),
            [attr] if !interface => {
                return Err(Error::new_spanned(
                    attr,
                    "bundle fields only support #[when(...)]",
                ));
            }
            [attr] if attr.path().is_ident("flatten") => {
                if !matches!(attr.meta, syn::Meta::Path(_)) {
                    return Err(Error::new_spanned(attr, "expected #[flatten]"));
                }
                flattened = true;
                None
            }
            [attr] => {
                domain.insert(attr, &field)?;
                None
            }
            [_, other, ..] => {
                return Err(Error::new_spanned(
                    other,
                    if interface {
                        "use only one of #[when(...)], #[flatten], #[clock] or #[reset(...)] per port"
                    } else {
                        "use only one #[when(...)] per bundle field"
                    },
                ));
            }
        };
        let external = if body.peek(Token![as]) {
            if flattened {
                return Err(body.error("alias the bundle members of a flattened port"));
            }
            body.parse::<Token![as]>()?;
            body.parse::<LitStr>()?
        } else {
            LitStr::new(&field.unraw().to_string(), field.span())
        };
        if !flattened && !port_names.insert(external.value()) {
            return Err(Error::new_spanned(
                external,
                if interface {
                    "duplicate interface port name"
                } else {
                    "duplicate bundle field name"
                },
            ));
        }
        body.parse::<Token![:]>()?;
        let data = body.parse::<Expr>()?;
        if !body.is_empty() {
            body.parse::<Token![,]>()?;
        }
        let domain_port = !attrs.is_empty() && when.is_none() && !flattened;
        let (reverse, data) = member(interface, &data, domain_port)?;
        if flattened {
            let flat = flatten::FlatPort::parse(&dsl, data, reverse, &port_list, &used)?;
            let flatten::FlatPort {
                view,
                ports: expanded,
                binding,
            } = flat;
            fields.push(quote!(pub #field: #view));
            ports.push(expanded);
            bindings.push(quote!(#field: #binding));
            has_flatten = true;
            continue;
        }
        let Shape { ty, view } = shape(&dsl, data)?;
        if interface {
            let dir = if reverse {
                quote!(Input)
            } else {
                quote!(Output)
            };
            let push = quote!(#port_list.push(#dsl::Port::#dir(#external, #ty)););
            ports.push(match &when {
                Some(condition) => quote!(if #condition { #push }),
                None => push,
            });
        } else {
            bundle.push(&field, &external, ty, reverse, when.as_ref());
        }
        if when.is_some() {
            fields.push(quote!(pub #field: ::core::option::Option<#view>));
            bindings.push(
                quote!(#field: source.#optional_projection(#external).map(::core::convert::Into::into)),
            );
        } else {
            fields.push(quote!(pub #field: #view));
            bindings.push(quote!(#field: source.#projection(#external).into()));
        }
    }
    if fields.is_empty() {
        return Err(body.error("expected at least one field"));
    }

    let count = ports.len();
    let methods = if interface {
        let implemented = interface_impl(&dsl, &name, params.clone(), domain)?;
        let check_names = has_flatten.then(|| {
            let mut names: Vec<_> = port_names.into_iter().collect();
            names.sort();
            quote!(let mut #used = ::std::collections::HashSet::from([#(#names),*]);)
        });
        quote! {
            #implemented

            impl<'a> #name<'a> {
                #vis fn ports(#params) -> ::std::vec::Vec<#dsl::Port<'static>> {
                    let mut #port_list = ::std::vec::Vec::with_capacity(#count);
                    #check_names
                    #(#ports)*
                    #port_list
                }

                #[track_caller]
                #vis fn bind(source: &'a #dsl::Circuit) -> Self {
                    Self { #(#bindings),* }
                }

                #[track_caller]
                #vis fn instance(source: &#dsl::Instance<'a>) -> Self {
                    Self { #(#bindings),* }
                }
            }
        }
    } else {
        let methods = bundle.methods(&dsl, &vis, params)?;
        quote! {
            impl #dsl::Endpoint for #name<'_> {
                fn to(self, target: Self) {
                    target.connect(self);
                }
            }

            impl<'a> #name<'a> {
                #methods

                #[track_caller]
                #vis fn bind(source: #dsl::Value<'a>) -> Self {
                    Self { #(#bindings),* }
                }

                #[track_caller]
                #vis fn view(source: #dsl::Value<'a>) -> #dsl::BundleView<'a, Self> {
                    source.into()
                }
            }

            impl<'a> ::core::convert::From<#dsl::Value<'a>> for #name<'a> {
                #[track_caller]
                fn from(value: #dsl::Value<'a>) -> Self {
                    Self::bind(value)
                }
            }
        }
    };
    Ok(quote! {
        #[derive(Clone, Copy)]
        #vis struct #name<'a> {
            #(#fields),*
        }

        #methods
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn reject_bundle(fields: TokenStream, expected: &str) {
        let error = declare
            .parse2(quote!(nzea bundle struct Data() { #fields }))
            .unwrap_err();
        assert!(error.to_string().contains(expected), "{error}");
    }

    #[test]
    fn flatten_requires_a_named_bundle_port_without_an_outer_alias() {
        for (port, expected) in [
            (quote!(#[flatten] data: Input(UInt(8))), "named bundle"),
            (quote!(#[flatten] link: Output(Valid(Bool))), "named bundle"),
            (
                quote!(#[flatten] link as "other": Input(Link())),
                "alias the bundle members",
            ),
            (
                quote!(#[flatten(prefix)] link: Input(Link())),
                "expected #[flatten]",
            ),
            (quote!(#[flatten] #[clock] link: Input(Link())), "only one"),
        ] {
            let error = declare
                .parse2(quote!(nzea interface struct Io() { #port }))
                .unwrap_err();
            assert!(error.to_string().contains(expected), "{error}");
        }
        reject_bundle(quote!(#[flatten] link: Link()), "only support #[when");
    }

    #[test]
    fn conditional_fields_need_distinct_hardware_names() {
        reject_bundle(
            quote!(#[when(true)] a as "pin": Bool, #[when(false)] b as "pin": Bool),
            "duplicate bundle field name",
        );
    }

    #[test]
    fn bundle_fields_accept_only_one_condition_and_no_domain_attributes() {
        reject_bundle(quote!(#[clock] clk: Clock), "only support #[when");
        reject_bundle(
            quote!(#[reset(active_low)] rst: Bool),
            "only support #[when",
        );
        reject_bundle(
            quote!(#[when(true)] #[when(false)] a: Bool),
            "only one #[when",
        );
    }
}
