//! Answers in Google's place, so that no test sends anything or costs anything.

use serde_json::{json, Value};
use std::collections::VecDeque;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::{Arc, Mutex};

#[derive(Default)]
struct State {
    /// What to answer the next questions with. After that, `usual`.
    next: VecDeque<(u16, Value)>,
    usual: Value,
    questions: Vec<Value>,
    sounds: Vec<Vec<u8>>,
    deleted: usize,
}

#[derive(Clone)]
pub struct Google {
    pub address: String,
    state: Arc<Mutex<State>>,
}

/// An answer whose text is `json`. It costs a dollar and a half.
pub fn answered(json: &Value) -> Value {
    json!({
        "status": "completed",
        "steps": [{"type": "model_output", "content": [{"type": "text", "text": json.to_string()}]}],
        "usage": {"total_input_tokens": 1_000_000, "total_output_tokens": 0, "total_thought_tokens": 0},
    })
}

/// One phrase, as a transcript.
pub fn said(text: &str) -> Value {
    answered(&json!({"segments": [
        {"start": "00:00.1", "end": "00:00.9", "speaker": "1", "text": text}]}))
}

impl Google {
    pub fn start() -> Google {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let google = Google {
            address: format!("http://{}", listener.local_addr().unwrap()),
            state: Arc::new(Mutex::new(State {
                usual: said("Mark."),
                ..Default::default()
            })),
        };
        let server = google.clone();
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let server = server.clone();
                std::thread::spawn(move || server.answer(stream.unwrap()));
            }
        });
        google
    }

    pub fn answer_next(&self, status: u16, body: Value) {
        self.state.lock().unwrap().next.push_back((status, body));
    }

    pub fn questions(&self) -> Vec<Value> {
        self.state.lock().unwrap().questions.clone()
    }

    pub fn sounds(&self) -> Vec<Vec<u8>> {
        self.state.lock().unwrap().sounds.clone()
    }

    pub fn deleted(&self) -> usize {
        self.state.lock().unwrap().deleted
    }

    fn answer(&self, stream: TcpStream) {
        let mut reader = BufReader::new(stream);
        let mut head = Vec::new();
        loop {
            let mut line = String::new();
            reader.read_line(&mut line).unwrap();
            if line.trim().is_empty() {
                break;
            }
            head.push(line.trim().to_string());
        }
        let header = |name: &str| {
            let mut fields = head.iter().filter_map(|l| l.split_once(": "));
            fields
                .find(|(n, _)| n.eq_ignore_ascii_case(name))
                .map(|(_, value)| value.to_string())
        };
        let length = header("content-length").map_or(0, |l| l.parse().unwrap());
        let mut body = vec![0; length];
        reader.read_exact(&mut body).unwrap();

        let (status, answer) = if header("x-goog-api-key").as_deref() == Some("test-key") {
            self.route(head.first().map_or("", |l| l), &body)
        } else {
            (403, json!({"error": {"message": "wrong key"}}))
        };
        let answer = answer.to_string();
        write!(
            reader.get_mut(),
            "HTTP/1.1 {status} x\r\nContent-Length: {}\r\nConnection: close\r\nx-goog-upload-url: {}/bytes\r\n\r\n{answer}",
            answer.len(),
            self.address
        )
        .unwrap();
    }

    fn route(&self, request: &str, body: &[u8]) -> (u16, Value) {
        let mut state = self.state.lock().unwrap();
        let path = request.split(' ').nth(1).unwrap_or_default();
        match (request.split(' ').next().unwrap_or_default(), path) {
            ("GET", _) | ("POST", "/upload/v1beta/files") => (200, json!({})),
            ("POST", "/bytes") => {
                state.sounds.push(body.to_vec());
                let file = json!({"name": "files/a", "uri": "test/files/a", "state": "ACTIVE"});
                (200, json!({"file": file}))
            }
            ("POST", "/v1beta/interactions") => {
                state.questions.push(serde_json::from_slice(body).unwrap());
                let usual = (200, state.usual.clone());
                state.next.pop_front().unwrap_or(usual)
            }
            ("DELETE", _) => {
                state.deleted += 1;
                (200, json!({}))
            }
            _ => (404, json!({"error": {"message": request}})),
        }
    }
}
