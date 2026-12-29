use proc_macro2::{Ident, TokenStream};
use quote::quote;
use syn::{Expr, Result, Token, ext::IdentExt, parse::ParseStream};

// rust-analyzer can lose joint spacing when macro_rules! forwards `:=`.
fn peek_assign(input: ParseStream) -> bool {
    input.peek(Token![:]) && input.peek2(Token![=])
}

pub(super) fn expand(input: ParseStream) -> Result<TokenStream> {
    let dsl = input.call(Ident::parse_any)?;
    let mut links = Vec::new();
    if input.is_empty() {
        return Err(input.error("expected a link of the form target := source"));
    }
    while !input.is_empty() {
        let target: Expr = input.parse()?;
        if !peek_assign(input) {
            return Err(input.error("expected `:=` after the link target"));
        }
        let mut adapters = Vec::new();
        let source = loop {
            input.parse::<Token![:]>()?;
            input.parse::<Token![=]>()?;
            let part: Expr = input.parse()?;
            if !peek_assign(input) {
                break part;
            }
            adapters.push(part);
        };
        if !input.is_empty() {
            input.parse::<Token![;]>()?;
        }
        let adapters = adapters.iter().rev();
        links.push(quote! { (#source) #(.via(#adapters))* .to(#target); });
    }
    Ok(quote! {{
        use #dsl::Endpoint as _;
        #(#links)*
    }})
}

#[cfg(test)]
mod tests {
    use super::*;
    use syn::parse::Parser;

    #[test]
    fn forwarded_punctuation_preserves_direct_and_chained_links() {
        let expand_links = |s| expand.parse_str(s).unwrap().to_string();
        assert_eq!(
            expand_links("nzea a : = b; out : = crate::Mask(3) : = Invert : = data"),
            expand_links("nzea a := b; out := crate::Mask(3) := Invert := data"),
        );
    }

    #[test]
    fn rejects_incomplete_links_and_missing_separators() {
        for bad in [
            quote!(),
            quote!(a),
            quote!(a = b),
            quote!(a : b),
            quote!(a :=),
            quote!(a := := b),
            quote!(a := b c := d),
        ] {
            assert!(expand.parse2(quote!(nzea #bad)).is_err(), "{bad}");
        }
    }
}
