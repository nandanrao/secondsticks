//! Which finds are the same slate (plan §5.13, part 3).

#![deny(
    clippy::disallowed_methods,
    clippy::disallowed_types,
    clippy::disallowed_macros
)]

use crate::utils::annotations::Annotation;

/// Finds this close together are one slate.
const APART_S: f64 = 5.0;

#[derive(Debug, Clone, PartialEq)]
pub struct Slate {
    pub start_s: f64,
    pub end_s: f64,
    /// The rows behind it.
    pub finds: Vec<i64>,
}

pub fn group(finds: &[&Annotation]) -> Vec<Slate> {
    let mut found: Vec<(f64, f64, i64)> = finds
        .iter()
        .filter_map(|f| Some((f.start_s?, f.end_s?, f.row)))
        .collect();
    found.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut slates: Vec<Slate> = Vec::new();
    for (start_s, end_s, row) in found {
        match slates.last_mut() {
            Some(last) if start_s - last.end_s <= APART_S => {
                last.end_s = last.end_s.max(end_s);
                last.finds.push(row);
            }
            _ => slates.push(Slate {
                start_s,
                end_s,
                finds: vec![row],
            }),
        }
    }
    slates
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::utils::annotations::Kind;

    #[test]
    fn heard_and_seen_together_is_one_slate() {
        let find = |row, start_s, end_s| Annotation {
            row,
            kind: Kind::SlateFound,
            source: String::new(),
            start_s,
            end_s,
            value: serde_json::Value::Null,
            run: String::new(),
        };
        let finds = [
            find(1, Some(6.2), Some(8.9)),
            find(2, Some(70.0), Some(76.0)),
            find(3, Some(3.0), Some(9.0)),
            find(4, None, None),
        ];
        let slates = group(&finds.iter().collect::<Vec<_>>());
        assert_eq!(slates.len(), 2);
        assert_eq!((slates[0].start_s, slates[0].end_s), (3.0, 9.0));
        assert_eq!(
            (&slates[0].finds, &slates[1].finds),
            (&vec![3, 1], &vec![2])
        );
    }
}
