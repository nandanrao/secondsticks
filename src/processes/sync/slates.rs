//! What the slates of a clip and a sound file say about whether, and how, they belong together.

#![deny(
    clippy::disallowed_methods,
    clippy::disallowed_types,
    clippy::disallowed_macros
)]

/// Two slates this close together, once the files are lined up, are the same slate.
const SAME_MOMENT_S: f64 = 6.0;

/// One reading of one slate in one file.
#[derive(Debug, Clone, PartialEq)]
pub struct Reading {
    /// The middle of where the slate was found.
    pub at_s: f64,
    pub scene: Option<String>,
    pub take: Option<u32>,
    pub closes_s: Option<f64>,
}

impl Reading {
    /// Its scene and take, if both could be read.
    pub fn label(&self) -> Option<(String, u32)> {
        let scene = self.scene.as_ref()?;
        let letters = scene.chars().filter(|c| c.is_alphanumeric());
        Some((letters.collect::<String>().to_uppercase(), self.take?))
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Said {
    /// Whether both files' slates say the same scene and take. `None` if one of them does not say.
    pub same_slate: Option<bool>,
    /// The offset by the slates, minus the offset by the sound.
    pub clap_apart_s: Option<f64>,
}

/// Compare the slates of two files that are already lined up.
pub fn compare(clip: &[Reading], sound: &[Reading], offset_s: f64) -> Said {
    let mut said = Said::default();
    for a in clip {
        for b in sound {
            if (a.at_s - b.at_s - offset_s).abs() > SAME_MOMENT_S {
                continue;
            }
            if let (Some(x), Some(y)) = (a.label(), b.label()) {
                said.same_slate = Some(said.same_slate == Some(true) || x == y);
            }
            if let (Some(x), Some(y)) = (a.closes_s, b.closes_s) {
                let apart = x - y - offset_s;
                if said
                    .clap_apart_s
                    .is_none_or(|best| apart.abs() < best.abs())
                {
                    said.clap_apart_s = Some(apart);
                }
            }
        }
    }
    said
}

/// The offset by the slates alone: both files hold one slate with the same scene and take, and both say when it closed.
pub fn offset(clip: &[Reading], sound: &[Reading]) -> Option<f64> {
    let mut found: Vec<f64> = Vec::new();
    for a in clip.iter().filter(|a| a.label().is_some()) {
        for b in sound.iter().filter(|b| b.label() == a.label()) {
            found.push(a.closes_s? - b.closes_s?);
        }
    }
    let first = *found.first()?;
    found
        .iter()
        .all(|o| (o - first).abs() < 0.1)
        .then_some(first)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn slate(at_s: f64, scene: &str, take: u32, closes_s: Option<f64>) -> Reading {
        Reading {
            at_s,
            scene: Some(scene.into()),
            take: Some(take),
            closes_s,
        }
    }

    #[test]
    fn only_slates_at_the_same_moment_are_compared() {
        let clip = [slate(5.0, "12-A", 3, Some(6.0))];
        let long = [
            slate(5.0, "12A", 2, Some(6.5)),
            slate(105.0, "12a", 3, Some(106.02)),
        ];
        let said = compare(&clip, &long, -100.0);
        assert_eq!(said.same_slate, Some(true));
        assert!((said.clap_apart_s.unwrap() + 0.02).abs() < 1e-9);
        assert_eq!(compare(&clip, &long, 0.0).same_slate, Some(false));
        assert_eq!(compare(&clip, &long, 50.0), Said::default());
    }

    #[test]
    fn slates_alone_give_an_offset_only_if_they_agree() {
        let clip = [slate(5.0, "12A", 3, Some(6.0))];
        let same = slate(8.0, "12A", 3, Some(9.0));
        assert_eq!(offset(&clip, std::slice::from_ref(&same)), Some(-3.0));
        assert_eq!(offset(&clip, &[slate(8.0, "12A", 4, Some(9.0))]), None);
        assert_eq!(offset(&clip, &[slate(8.0, "12A", 3, None)]), None);
        let again = slate(60.0, "12A", 3, Some(62.0));
        assert_eq!(offset(&clip, &[same, again]), None);
    }
}
