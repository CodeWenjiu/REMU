use proc_macro2::TokenStream;
use quote::{format_ident, quote};
use syn::{
    Expr, FieldValue, ItemFn, Local, Member, Pat,
    ext::IdentExt,
    parse_quote_spanned,
    spanned::Spanned,
    visit_mut::{self, VisitMut},
};

pub(super) fn expand(mut function: ItemFn) -> TokenStream {
    Bindings.visit_block_mut(&mut function.block);
    quote!(#function)
}

struct Bindings;

impl VisitMut for Bindings {
    fn visit_item_mut(&mut self, _: &mut syn::Item) {}

    fn visit_field_value_mut(&mut self, field: &mut FieldValue) {
        visit_mut::visit_field_value_mut(self, field);
        if let Member::Named(ident) = &field.member {
            infer(&mut field.expr, &ident.unraw().to_string());
        }
    }

    fn visit_local_mut(&mut self, local: &mut Local) {
        visit_mut::visit_local_mut(self, local);
        let mut pat = &local.pat;
        if let Pat::Type(typed) = pat {
            pat = &typed.pat;
        }
        if let (Pat::Ident(binding), Some(init)) = (pat, &mut local.init) {
            infer(&mut init.expr, &binding.ident.unraw().to_string());
        }
    }
}

fn infer(expr: &mut Expr, name: &str) {
    let span = expr.span();
    match expr {
        Expr::Paren(paren) => infer(&mut paren.expr, name),
        Expr::Group(group) => infer(&mut group.expr, name),
        Expr::MethodCall(call) if call.method == "collect" => {
            if let Expr::MethodCall(map) = &mut *call.receiver
                && map.method == "map"
                && let Some(Expr::Closure(closure)) = map.args.first_mut()
            {
                infer(&mut closure.body, name);
            }
        }
        Expr::MethodCall(call) => {
            let arity = match call.method.to_string().as_str() {
                "reg" | "reg_init" | "reg_next" | "wire" => 1,
                "reg_enable" | "reg_next_init" | "reg_with_clock" => 2,
                _ => return,
            };
            if call.args.len() != arity || call.turbofish.is_some() {
                return;
            }
            let method = format_ident!("{}_named", call.method);
            let receiver = &call.receiver;
            let args = &call.args;
            let vars = (0..arity)
                .map(|i| format_ident!("__arg{i}"))
                .collect::<Vec<_>>();
            let first = &vars[0];
            let ty = match call.method.to_string().as_str() {
                "reg" | "reg_with_clock" | "wire" => quote!(#first),
                _ => quote!(#first.ty()),
            };
            *expr = parse_quote_spanned! {span=>
                match (&(#receiver), #args) {
                    (__receiver, #(#vars),*) => __receiver.#method(
                        &__receiver.unique_typed_name(#name, &#ty), #(#vars),*
                    )
                }
            };
        }
        Expr::Call(call) => {
            let Expr::Path(path) = &mut *call.func else {
                return;
            };
            let associated = path.path.segments.len() > 1;
            let function = &mut path.path.segments.last_mut().unwrap().ident;
            if (function == "view" || function == "bind") && call.args.len() == 1 {
                infer(&mut call.args[0], name);
            } else if function == "from_fn"
                && let Some(Expr::Closure(closure)) = call.args.first_mut()
            {
                infer(&mut closure.body, name);
            } else if function == "reg_init" && associated && call.args.len() == 2 {
                let args = &call.args;
                *function = format_ident!("reg_init_named");
                *expr = parse_quote_spanned! {span=>
                    match (#args) {
                        (__domain, __initial) => #path(
                            __domain, &__domain.unique_signal_name(#name), __initial
                        )
                    }
                };
            }
        }
        _ => {}
    }
}
