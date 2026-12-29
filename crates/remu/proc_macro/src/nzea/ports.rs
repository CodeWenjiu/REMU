use proc_macro2::{Ident, TokenStream};
use quote::{format_ident, quote};
use syn::{Attribute, Error, Meta, Result};

#[derive(Default)]
pub(super) struct DomainFields {
    clock: Option<Ident>,
    reset: Option<(Ident, Ident)>,
}

impl DomainFields {
    pub(super) fn insert(&mut self, attr: &Attribute, field: &Ident) -> Result<()> {
        if attr.path().is_ident("clock") {
            if !matches!(attr.meta, Meta::Path(_)) {
                return Err(Error::new_spanned(attr, "expected #[clock]"));
            }
            if self.clock.is_some() {
                return Err(Error::new_spanned(attr, "duplicate clock port"));
            }
            self.clock = Some(field.clone());
        } else if attr.path().is_ident("reset") {
            if self.reset.is_some() {
                return Err(Error::new_spanned(attr, "duplicate reset port"));
            }
            let polarity = attr.parse_args::<Ident>()?;
            let variant = match polarity.to_string().as_str() {
                "active_high" => format_ident!("ActiveHigh"),
                "active_low" => format_ident!("ActiveLow"),
                _ => {
                    return Err(Error::new_spanned(
                        polarity,
                        "expected active_high or active_low",
                    ));
                }
            };
            self.reset = Some((field.clone(), variant));
        } else {
            return Err(Error::new_spanned(
                attr,
                "expected #[when(...)], #[flatten], #[clock] or #[reset(...)]",
            ));
        }
        Ok(())
    }

    pub(super) fn method(self, dsl: &Ident) -> Result<TokenStream> {
        let (clock, reset, polarity) = match (self.clock, self.reset) {
            (None, None) => return Ok(TokenStream::new()),
            (Some(clock), Some((reset, polarity))) => (clock, reset, polarity),
            (Some(clock), None) => {
                return Err(Error::new_spanned(clock, "missing #[reset(...)] port"));
            }
            (None, Some((reset, _))) => {
                return Err(Error::new_spanned(reset, "missing #[clock] port"));
            }
        };
        Ok(quote! {
            fn domain_ports(&self) -> ::core::option::Option<#dsl::DomainPorts<'a>> {
                ::core::option::Option::Some(#dsl::DomainPorts {
                    clock: self.#clock,
                    reset: self.#reset,
                    polarity: #dsl::ResetPolarity::#polarity,
                })
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use syn::parse::Parser;

    fn reject(fields: TokenStream, expected: &str) {
        let error = super::super::declare
            .parse2(quote!(nzea interface struct TestIo() { #fields }))
            .unwrap_err();
        assert!(error.to_string().contains(expected), "{error}");
    }

    #[test]
    fn clock_and_reset_are_a_single_unconditional_input_pair() {
        reject(quote!(#[clock] clk: Input(Clock)), "missing #[reset");
        reject(
            quote!(#[reset(active_low)] rst: Input(Bool)),
            "missing #[clock",
        );
        reject(
            quote!(#[clock] a: Input(Clock), #[clock] b: Input(Clock)),
            "duplicate clock",
        );
        reject(
            quote!(#[reset(active_high)] a: Input(Bool), #[reset(active_low)] b: Input(Bool)),
            "duplicate reset",
        );
        reject(quote!(#[clock] clk: Output(Clock)), "must be inputs");
        reject(
            quote!(#[reset(active_high)] rst: Output(Bool)),
            "must be inputs",
        );
        reject(quote!(#[when(true)] #[clock] clk: Input(Clock)), "only one");
        reject(
            quote!(#[reset(active_low)] #[when(true)] rst: Input(Bool)),
            "only one",
        );
    }

    #[test]
    fn polarity_is_explicit_and_only_applies_to_resets() {
        reject(
            quote!(#[clock(active_low)] clk: Input(Clock)),
            "expected #[clock]",
        );
        reject(
            quote!(#[reset(low)] rst: Input(Bool)),
            "expected active_high or active_low",
        );
        reject(
            quote!(#[reset] rst: Input(Bool)),
            "expected attribute arguments",
        );
    }
}
