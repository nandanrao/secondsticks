//! The shape of a question to a model that is asked with a prompt.

#![deny(
    clippy::disallowed_methods,
    clippy::disallowed_types,
    clippy::disallowed_macros
)]

use super::table::Model;
use serde_json::{json, Value};

/// The answer will be JSON in the shape of `schema`. Google keeps a request for up to 55 days unless `store` is
/// false.
pub fn question(model: &Model, parts: Vec<Value>, schema: Value) -> Value {
    json!({
        "model": model.id(),
        "store": false,
        "input": parts,
        "generation_config": {"thinking_level": "low"},
        "response_format": {"type": "text", "mime_type": "application/json", "schema": schema},
    })
}

pub fn text(text: impl Into<String>) -> Value {
    json!({"type": "text", "text": text.into()})
}

pub fn picture(base64: &str) -> Value {
    json!({"type": "image", "data": base64, "mime_type": "image/jpeg"})
}
