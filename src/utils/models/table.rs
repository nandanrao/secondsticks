//! The models, what each can do and what it costs (plan §4).

#![deny(
    clippy::disallowed_methods,
    clippy::disallowed_types,
    clippy::disallowed_macros
)]

/// Prices are dollars for a million tokens, from Google's pages in December 2026.
#[derive(Debug, Clone, PartialEq)]
pub struct Model {
    /// As in the settings and in the database.
    pub name: &'static str,
    pub style: Style,
    input_price: f64,
    output_price: f64,
    audio_tokens_per_second: f64,
    /// For the estimate only: what a minute used on 15 clips of the first film, thinking included.
    output_tokens_per_minute: f64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Style {
    /// Made for transcribing: gives the time of every word.
    Transcriber,
    /// Asked with a prompt: gives the time of each phrase.
    Asked,
}

/// What a model is wanted for, as in the settings.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Job {
    Transcribe,
    /// Reading text.
    Read,
    /// Looking at pictures.
    Look,
}

const MODELS: [Model; 3] = [
    Model {
        name: "gemini/gemini-transcribe-1",
        style: Style::Transcriber,
        input_price: 1.25,
        output_price: 7.5,
        audio_tokens_per_second: 25.0,
        output_tokens_per_minute: 175.0,
    },
    Model {
        name: "gemini/gemini-helium",
        style: Style::Asked,
        input_price: 1.5,
        output_price: 7.5,
        audio_tokens_per_second: 35.0,
        output_tokens_per_minute: 900.0,
    },
    Model {
        name: "gemini/gemini-4-neon",
        style: Style::Asked,
        input_price: 3.0,
        output_price: 15.0,
        audio_tokens_per_second: 35.0,
        output_tokens_per_minute: 1800.0,
    },
];

#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Usage {
    pub input_tokens: u64,
    /// Thinking is charged as output.
    pub output_tokens: u64,
}

impl Model {
    /// A model with no known price is refused, since its cost could not be shown first.
    pub fn named(name: &str, job: Job) -> Result<&'static Model, String> {
        let can = |m: &&Model| job == Job::Transcribe || m.style == Style::Asked;
        MODELS
            .iter()
            .filter(can)
            .find(|m| m.name == name)
            .ok_or_else(|| {
                let known: Vec<&str> = MODELS.iter().filter(can).map(|m| m.name).collect();
                format!("no model {name} for this; use one of: {}", known.join(", "))
            })
    }

    /// The name Google uses.
    pub fn id(&self) -> &'static str {
        self.name.trim_start_matches("gemini/")
    }

    pub fn cost(&self, usage: Usage) -> f64 {
        let dollars = usage.input_tokens as f64 * self.input_price
            + usage.output_tokens as f64 * self.output_price;
        dollars / 1e6
    }

    pub fn estimate_sound(&self, seconds: f64) -> f64 {
        self.cost(Usage {
            input_tokens: (seconds * self.audio_tokens_per_second) as u64,
            output_tokens: (seconds / 60.0 * self.output_tokens_per_minute) as u64,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_hour_costs_about_what_google_says() {
        let model = Model::named("gemini/gemini-transcribe-1", Job::Transcribe).unwrap();
        let hour = model.estimate_sound(3600.0);
        assert!((0.18..0.20).contains(&hour), "{hour}");
    }

    #[test]
    fn an_unknown_model_is_refused_with_the_ones_there_are() {
        let error = Model::named("gemini/other", Job::Transcribe).unwrap_err();
        assert!(error.contains("gemini/gemini-helium"), "{error}");
    }

    #[test]
    fn a_transcriber_cannot_look_at_pictures() {
        assert!(Model::named("gemini/gemini-transcribe-1", Job::Look).is_err());
    }
}
