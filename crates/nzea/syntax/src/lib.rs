use proc_macro2::{Ident, TokenStream};
use quote::{format_ident, quote};
use syn::{
    Attribute, Error, Expr, ExprCall, ExprPath, LitStr, PatType, Result, Token, Visibility, braced,
    ext::IdentExt,
    parenthesized,
    parse::{ParseStream, Parser},
    visit_mut::{self, VisitMut},
};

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
        "UInt" | "SInt" | "Bundle" | "Vector" => return Ok(raw(expr)),
        id if id.starts_with(char::is_uppercase) => (quote!(#path::ty(#args)), quote!(#path<'a>)),
        _ => return Ok(raw(expr)),
    };
    Ok(Shape {
        ty,
        view: quote!(#dsl::BundleView<'a, #fields>),
    })
}

fn member(dsl: &Ident, interface: bool, data: &Expr) -> Result<(TokenStream, Shape)> {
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
        return Ok((quote!(#dsl::Port::#dir), shape(dsl, payload(call)?)?));
    }
    if let Expr::Call(call) = data
        && matches!(&*call.func, Expr::Path(p) if p.path.is_ident("Flipped"))
    {
        return Ok((quote!(#dsl::Field::flipped), shape(dsl, payload(call)?)?));
    }
    Ok((quote!(#dsl::Field::aligned), shape(dsl, data)?))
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

fn interface_impl(dsl: &Ident, name: &Ident, params: TokenStream) -> Result<TokenStream> {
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

fn condition(input: ParseStream, interface: bool) -> Result<Option<Expr>> {
    let mut condition = None;
    for attr in input.call(Attribute::parse_outer)? {
        if !interface || !attr.path().is_ident("when") {
            return Err(Error::new_spanned(
                attr,
                "only interface ports support #[when(...)]",
            ));
        }
        if condition.is_some() {
            return Err(Error::new_spanned(attr, "duplicate #[when(...)] on port"));
        }
        condition = Some(attr.parse_args()?);
    }
    Ok(condition)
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
    let mut types = Vec::new();
    let mut ports = Vec::new();
    let mut bindings = Vec::new();
    let mut port_names = std::collections::HashSet::new();
    let port_list = Ident::new("ports", proc_macro2::Span::mixed_site());
    let projection = if interface {
        quote!(signal)
    } else {
        quote!(field)
    };
    while !body.is_empty() {
        let when = condition(&body, interface)?;
        let field: Ident = body.parse()?;
        let external = if body.peek(Token![as]) {
            body.parse::<Token![as]>()?;
            body.parse::<LitStr>()?
        } else {
            LitStr::new(&field.unraw().to_string(), field.span())
        };
        if interface && !port_names.insert(external.value()) {
            return Err(Error::new_spanned(
                external,
                "duplicate interface port name",
            ));
        }
        body.parse::<Token![:]>()?;
        let (constructor, Shape { ty, view }) = member(&dsl, interface, &body.parse()?)?;
        let declaration = quote!(#constructor(#external, #ty));
        if let Some(condition) = when {
            fields.push(quote!(pub #field: ::core::option::Option<#view>));
            ports.push(quote!(if #condition { #port_list.push(#declaration); }));
            bindings.push(
                quote!(#field: source.optional_signal(#external).map(::core::convert::Into::into)),
            );
        } else {
            fields.push(quote!(pub #field: #view));
            if interface {
                ports.push(quote!(#port_list.push(#declaration);));
            } else {
                types.push(declaration);
            }
            bindings.push(quote!(#field: source.#projection(#external).into()));
        }
        if !body.is_empty() {
            body.parse::<Token![,]>()?;
        }
    }
    if fields.is_empty() {
        return Err(body.error("expected at least one field"));
    }

    let methods = if interface {
        let implemented = interface_impl(&dsl, &name, params.clone())?;
        let count = ports.len();
        quote! {
            #implemented

            impl<'a> #name<'a> {
                #vis fn ports(#params) -> ::std::vec::Vec<#dsl::Port<'static>> {
                    let mut #port_list = ::std::vec::Vec::with_capacity(#count);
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
        quote! {
            impl<'a> #name<'a> {
                #vis fn ty(#params) -> #dsl::Type {
                    #dsl::Type::Bundle(vec![#(#types),*])
                }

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
