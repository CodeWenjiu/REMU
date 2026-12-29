use proc_macro2::{Ident, TokenStream};
use quote::quote;
use syn::{Expr, Result, Token, ext::IdentExt, parse::ParseStream};

syn::custom_punctuation!(Assign, :=);

pub(super) fn expand(input: ParseStream) -> Result<TokenStream> {
    let dsl = input.call(Ident::parse_any)?;
    let mut links = Vec::new();
    if input.is_empty() {
        return Err(input.error("expected a link of the form target := source"));
    }
    while !input.is_empty() {
        let target: Expr = input.parse()?;
        if !input.peek(Assign) {
            return Err(input.error("expected `:=` after the link target"));
        }
        let mut adapters = Vec::new();
        let source = loop {
            input.parse::<Assign>()?;
            let part: Expr = input.parse()?;
            if !input.peek(Assign) {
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
    fn rejects_incomplete_links_and_missing_separators() {
        for bad in [
            quote!(),
            quote!(a),
            quote!(a = b),
            quote!(a :=),
            quote!(a := := b),
            quote!(a := b c := d),
        ] {
            assert!(expand.parse2(quote!(nzea #bad)).is_err(), "{bad}");
        }
    }
}
