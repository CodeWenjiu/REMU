//! Read the RTL generator’s `<Design>.stats.toml` and evaluate derived metrics.

remu_macro::mod_prv!(expr, schema);

// Crate-facing API of the schema. `Counter`/`Derived`/`Region` stay unnamed
// outside: consumers read the fields of the values they are handed.
pub(crate) use expr::Unavailable;
pub(crate) use schema::StatSchema;
