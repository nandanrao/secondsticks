//! Opening the envelope a model's answer comes in.

#![deny(
    clippy::disallowed_methods,
    clippy::disallowed_types,
    clippy::disallowed_macros
)]

use super::table::Usage;
use serde::de::DeserializeOwned;
use serde::Deserialize;
use serde_json::Value;

#[derive(Debug, Deserialize)]
struct Interaction {
    status: String,
    #[serde(default)]
    steps: Vec<Step>,
    #[serde(default)]
    errors: Vec<Fault>,
}

#[derive(Debug, Deserialize)]
struct Step {
    #[serde(rename = "type")]
    kind: String,
    #[serde(default)]
    content: Vec<Content>,
}

#[derive(Debug, Deserialize)]
pub struct Content {
    #[serde(default)]
    pub text: String,
    #[serde(default)]
    pub annotations: Vec<Value>,
}

#[derive(Debug, Default, Deserialize)]
struct Tokens {
    #[serde(default)]
    total_input_tokens: u64,
    #[serde(default)]
    total_output_tokens: u64,
    #[serde(default)]
    total_thought_tokens: u64,
}

#[derive(Debug, Deserialize)]
struct Fault {
    #[serde(default)]
    message: String,
}

pub fn usage(answer: &Value) -> Usage {
    let tokens = Tokens::deserialize(&answer["usage"]).unwrap_or_default();
    Usage {
        input_tokens: tokens.total_input_tokens,
        output_tokens: tokens.total_output_tokens + tokens.total_thought_tokens,
    }
}

/// What the model said, if it finished.
pub fn output(answer: &Value) -> Result<Vec<Content>, String> {
    let answer = Interaction::deserialize(answer)
        .map_err(|e| format!("Gemini's answer has the wrong shape: {e}"))?;
    if answer.status != "completed" {
        let why: Vec<&str> = answer.errors.iter().map(|e| e.message.as_str()).collect();
        return Err(format!(
            "Gemini did not finish: {} {}",
            answer.status,
            why.join("; ")
        ));
    }
    let said = answer
        .steps
        .into_iter()
        .filter(|s| s.kind == "model_output");
    Ok(said.flat_map(|s| s.content).collect())
}

/// The JSON a model was asked for.
pub fn json<T: DeserializeOwned>(answer: &Value) -> Result<T, String> {
    let text: String = output(answer)?.iter().map(|c| c.text.as_str()).collect();
    serde_json::from_str(&text)
        .map_err(|e| format!("the model did not answer in the shape asked for: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn thinking_is_counted_as_output() {
        let answer = json!({"usage": {"total_input_tokens": 100, "total_output_tokens": 20, "total_thought_tokens": 5}});
        let used = usage(&answer);
        assert_eq!((used.input_tokens, used.output_tokens), (100, 25));
    }

    #[test]
    fn an_unfinished_answer_is_an_error() {
        let answer = json!({"status": "incomplete", "steps": []});
        assert!(output(&answer).unwrap_err().contains("incomplete"));
        assert!(output(&json!({"error": 1})).is_err());
    }
}
