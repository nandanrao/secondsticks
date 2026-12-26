//! Talking to Gemini: send a file, ask about it, and delete it again.

use anyhow::{anyhow, Context, Result};
use reqwest::blocking::{Client, RequestBuilder, Response};
use reqwest::header::HeaderValue;
use reqwest::StatusCode;
use serde_json::{json, Value};
use std::path::Path;
use std::time::Duration;

const GOOGLE: &str = "https://generativelanguage.googleapis.com";
/// Lets the tests answer in Google's place.
const ANOTHER_ADDRESS: &str = "SECONDSTICKS_GEMINI_URL";
/// Seconds to wait before each new try: about a minute in all, since limits are counted by the minute.
const WAITS: [u64; 5] = [2, 4, 8, 16, 32];
const LONGEST_ANSWER: Duration = Duration::from_secs(20 * 60);

pub struct Gemini {
    client: Client,
    address: String,
    key: HeaderValue,
}

/// Why a call failed.
#[derive(Debug)]
pub enum CallError {
    /// Every other file would fail too: no credit, a refused key, or a limit that does not pass.
    Account(anyhow::Error),
    File(anyhow::Error),
}

#[derive(Debug, PartialEq)]
enum Verdict {
    Good,
    TryAgain,
    StopEverything,
    Failed,
}

fn verdict(status: StatusCode) -> Verdict {
    match status.as_u16() {
        200..=299 => Verdict::Good,
        408 | 429 | 500..=599 => Verdict::TryAgain,
        401..=403 => Verdict::StopEverything,
        _ => Verdict::Failed,
    }
}

impl Gemini {
    pub fn new(key: &str) -> Result<Gemini> {
        let mut key = HeaderValue::from_str(key).context("the Gemini key has odd characters")?;
        key.set_sensitive(true);
        Ok(Gemini {
            client: Client::builder().timeout(LONGEST_ANSWER).build()?,
            address: std::env::var(ANOTHER_ADDRESS).unwrap_or_else(|_| GOOGLE.into()),
            key,
        })
    }

    /// Whether the key works and the model exists. Free.
    pub fn check(&self, model: &str) -> Result<()> {
        let request = || self.client.get(self.url(&format!("v1beta/models/{model}")));
        match self.send(request) {
            Ok(_) => Ok(()),
            Err(CallError::Account(e) | CallError::File(e)) => {
                Err(e.context(format!("cannot use {model}")))
            }
        }
    }

    /// Send `audio`, then ask what `body` makes of its address.
    pub fn ask(&self, audio: &Path, body: impl Fn(&str) -> Value) -> Result<Value, CallError> {
        let file = self.upload(audio)?;
        let answer = self.ask_about(&file, body);
        let name = file["name"].as_str().unwrap_or_default();
        let deleted = self.send(|| self.client.delete(self.url(&format!("v1beta/{name}"))));
        if let Err(CallError::Account(e) | CallError::File(e)) = deleted {
            eprintln!(
                "could not delete {name} from Google, which deletes it after 48 hours: {e:#}"
            );
        }
        answer
    }

    fn ask_about(&self, file: &Value, body: impl Fn(&str) -> Value) -> Result<Value, CallError> {
        let uri = self.when_ready(file)?;
        let url = self.url("v1beta/interactions");
        let body = body(&uri);
        json_of(self.send(|| self.client.post(&url).json(&body))?)
    }

    fn upload(&self, audio: &Path) -> Result<Value, CallError> {
        let bytes = std::fs::read(audio)
            .with_context(|| format!("reading {}", audio.display()))
            .map_err(CallError::File)?;
        let started = self.send(|| {
            self.client
                .post(self.url("upload/v1beta/files"))
                .header("X-Goog-Upload-Protocol", "resumable")
                .header("X-Goog-Upload-Command", "start")
                .header("X-Goog-Upload-Header-Content-Length", bytes.len())
                .header("X-Goog-Upload-Header-Content-Type", "audio/flac")
                .json(&json!({"file": {"display_name": "sound"}}))
        })?;
        let address = started
            .headers()
            .get("x-goog-upload-url")
            .and_then(|url| url.to_str().ok())
            .ok_or_else(|| {
                CallError::File(anyhow!("Google gave no address to send the sound to"))
            })?;
        let sent = self.send(|| {
            self.client
                .post(address)
                .header("X-Goog-Upload-Offset", "0")
                .header("X-Goog-Upload-Command", "upload, finalize")
                .body(bytes.clone())
        })?;
        let mut answer = json_of(sent)?;
        Ok(answer["file"].take())
    }

    /// A file cannot be used until Google has looked at it. Usually it is ready at once.
    fn when_ready(&self, file: &Value) -> Result<String, CallError> {
        let mut file = file.clone();
        for wait in WAITS {
            let uri = file["uri"].as_str().map(str::to_string);
            match (file["state"].as_str(), uri) {
                (Some("ACTIVE"), Some(uri)) => return Ok(uri),
                (Some("PROCESSING"), _) => std::thread::sleep(Duration::from_secs(wait)),
                _ => break,
            }
            let name = file["name"].as_str().unwrap_or_default().to_string();
            file = json_of(self.send(|| self.client.get(self.url(&format!("v1beta/{name}"))))?)?;
        }
        Err(CallError::File(anyhow!(
            "Google could not take the sound: {file}"
        )))
    }

    fn url(&self, path: &str) -> String {
        format!("{}/{path}", self.address)
    }

    /// Tries again only where the request was not carried out, so nothing is paid for twice.
    fn send(&self, request: impl Fn() -> RequestBuilder) -> Result<Response, CallError> {
        let mut waits = WAITS.iter();
        loop {
            let result = request().header("x-goog-api-key", self.key.clone()).send();
            let (error, verdict, limited) = match result {
                Ok(response) => match verdict(response.status()) {
                    Verdict::Good => return Ok(response),
                    verdict => {
                        let limited = response.status() == StatusCode::TOO_MANY_REQUESTS;
                        (reason(response), verdict, limited)
                    }
                },
                Err(e) if e.is_connect() => (e.without_url().into(), Verdict::TryAgain, false),
                Err(e) => (e.without_url().into(), Verdict::Failed, false),
            };
            match (verdict, waits.next()) {
                (Verdict::TryAgain, Some(wait)) => std::thread::sleep(Duration::from_secs(*wait)),
                (Verdict::StopEverything, _) => return Err(CallError::Account(error)),
                (Verdict::TryAgain, None) if limited => return Err(CallError::Account(error)),
                _ => return Err(CallError::File(error)),
            }
        }
    }
}

fn json_of(response: Response) -> Result<Value, CallError> {
    response
        .json()
        .map_err(|e| CallError::File(anyhow!(e.without_url()).context("reading Gemini's answer")))
}

fn reason(response: Response) -> anyhow::Error {
    let status = response.status();
    let text = response.text().unwrap_or_default();
    let message = serde_json::from_str::<Value>(&text)
        .ok()
        .and_then(|v| v["error"]["message"].as_str().map(str::to_string));
    let message = message.unwrap_or_else(|| text.chars().take(300).collect());
    anyhow!("Gemini answered {status}: {message}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn knows_what_is_worth_trying_again() {
        let of = |code| verdict(StatusCode::from_u16(code).unwrap());
        assert_eq!(of(200), Verdict::Good);
        assert!([408, 429, 500, 503]
            .map(of)
            .iter()
            .all(|v| *v == Verdict::TryAgain));
        assert!([401, 402, 403]
            .map(of)
            .iter()
            .all(|v| *v == Verdict::StopEverything));
        assert_eq!(of(400), Verdict::Failed);
    }
}
