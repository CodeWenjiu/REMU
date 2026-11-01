//! Reedline integration: completer, highlighter, validator, and prompt.

remu_macro::mod_prv!(completer, highlighter, prompt, validator);

pub(crate) use completer::RemuCompleter;
pub(crate) use highlighter::RemuHighlighter;
pub(crate) use prompt::get_prompt;
pub(crate) use validator::RemuValidator;
