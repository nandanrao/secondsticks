//! What a correction keeps of the answer it corrects (plan §5.11).

#![deny(
    clippy::disallowed_methods,
    clippy::disallowed_types,
    clippy::disallowed_macros
)]

use crate::utils::annotations::Annotation;
use serde_json::Value;

/// A correction laid over what it corrects: fields left out keep their value.
pub fn merge(corrected: &[&Annotation], given: &Value) -> Value {
    let Value::Object(given) = given else {
        return given.clone();
    };
    let mut merged = serde_json::Map::new();
    let mut lay_over = |value: &Value| {
        for (field, v) in value.as_object().into_iter().flatten() {
            if !v.is_null() || !merged.contains_key(field) {
                merged.insert(field.clone(), v.clone());
            }
        }
    };
    // The clap time from the sound is finer than a frame, so sound goes over picture.
    for row in corrected.iter().filter(|r| r.way() != "sound") {
        lay_over(&row.value);
    }
    for row in corrected.iter().filter(|r| r.way() == "sound") {
        lay_over(&row.value);
    }
    merged.extend(given.clone());
    Value::Object(merged)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::utils::annotations::Kind;
    use serde_json::json;

    fn row(id: i64, source: &str, value: Value) -> Annotation {
        Annotation {
            row: id,
            kind: Kind::SlateRead,
            source: source.into(),
            start_s: None,
            end_s: None,
            value,
            run: "a".into(),
        }
    }

    #[test]
    fn a_correction_keeps_the_fields_it_leaves_out() {
        let sound = row(
            1,
            "sound:m",
            json!({"take": 1, "closes_s": 9.4127, "roll": null}),
        );
        let picture = row(
            2,
            "picture:m",
            json!({"take": 7, "closes_s": 9.4167, "roll": "A028"}),
        );
        let merged = merge(&[&sound, &picture], &json!({"take": 4}));
        assert_eq!(
            merged,
            json!({"take": 4, "closes_s": 9.4127, "roll": "A028"})
        );
        assert_eq!(
            merge(&[&sound], &json!({"closes_s": null}))["closes_s"],
            Value::Null
        );
    }
}
