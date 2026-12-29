//! Typst plugin wrapper for `pulse_wave::render_figure`.
//!
//! Built as a wasm32 cdylib: Typst reads the dump and passes its bytes, the
//! JSON spec carries the scope, signal order, tick window and spacing, and
//! the result is an SVG image. Rebuild with `just wave-plugin` (the target
//! needs `-Zbuild-std` because the dev shell ships no wasm std).

#[cfg(target_arch = "wasm32")]
mod wasm {
    use serde::Deserialize;
    use wasm_minimal_protocol::wasm_func;

    wasm_minimal_protocol::initiate_protocol!();

    #[derive(Deserialize)]
    struct FigureSpec {
        scope: String,
        signals: Vec<String>,
        at: Option<String>,
        px: f64,
    }

    #[wasm_func]
    fn render(wave: &[u8], spec: &[u8]) -> Result<Vec<u8>, String> {
        let spec: FigureSpec =
            serde_json::from_slice(spec).map_err(|e| format!("bad figure spec: {e}"))?;
        let at: Option<pulse_wave::SerdeRange<u64>> = match spec.at.as_deref() {
            Some(text) => Some(
                text.parse()
                    .map_err(|e| format!("bad tick window '{text}': {e}"))?,
            ),
            None => None,
        };
        let svg =
            pulse_wave::cmd::render_figure(wave.to_vec(), &spec.scope, &spec.signals, at, spec.px)
                .map_err(|e| e.to_string())?;
        Ok(svg.into_bytes())
    }
}
