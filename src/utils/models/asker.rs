//! Asking one model, and adding up what it costs.

use super::answer;
use super::gemini::Gemini;
use super::key;
use super::table::Model;
use crate::utils::settings::project::Project;
use anyhow::Result;
use serde_json::Value;
use std::path::Path;
use std::sync::{Mutex, PoisonError};

pub struct Asker {
    pub model: &'static Model,
    gemini: Gemini,
    spent: Mutex<f64>,
}

impl Asker {
    /// Checks the key and the model first, which is free.
    pub fn new(project: &Project, model: &'static Model) -> Result<Asker> {
        let gemini = Gemini::new(&key::gemini(&project.root)?)?;
        gemini.check(model.id())?;
        Ok(Asker {
            model,
            gemini,
            spent: Mutex::new(0.0),
        })
    }

    pub fn ask(&self, body: &Value) -> Result<Value> {
        self.gemini.ask(body).inspect(|a| self.count(a))
    }

    pub fn ask_about(&self, sound: &Path, body: impl Fn(&str) -> Value) -> Result<Value> {
        self.gemini
            .ask_about(sound, body)
            .inspect(|a| self.count(a))
    }

    /// Dollars so far. An answer that turns out to be useless was paid for too.
    pub fn spent(&self) -> f64 {
        *self.spent.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn count(&self, answer: &Value) {
        let cost = self.model.cost(answer::usage(answer));
        *self.spent.lock().unwrap_or_else(PoisonError::into_inner) += cost;
    }
}
