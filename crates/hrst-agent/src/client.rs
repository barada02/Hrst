use serde_json::{Value, json};
use std::cell::Cell;
use std::fmt;
use std::time::Duration;

/// Where to find the model. Works with any OpenAI-compatible server.
#[derive(Clone)]
pub struct Settings {
    /// For example `https://api.openai.com/v1` or `http://localhost:11434/v1`.
    pub base_url: String,
    pub model: String,
    /// Local servers usually need none.
    pub api_key: Option<String>,
}

pub struct Client {
    settings: Settings,
    http: ureq::Agent,
    usage: Cell<Usage>,
}

/// What a client has used so far, as reported by the server.
#[derive(Clone, Copy, Default, Debug, PartialEq)]
pub struct Usage {
    pub requests: u64,
    pub tokens_in: u64,
    pub tokens_out: u64,
}

impl fmt::Display for Usage {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        write!(f, "{} request(s), {} tokens in, {} tokens out", self.requests, self.tokens_in, self.tokens_out)
    }
}

/// Waits before trying again when the server is busy.
const BACKOFF: [Duration; 3] = [Duration::from_secs(1), Duration::from_secs(4), Duration::from_secs(12)];

pub struct ChatError {
    pub text: String,
    /// The server understood us but did not accept the request.
    pub refused: bool,
}

impl Client {
    pub fn new(settings: Settings) -> Client {
        let http = ureq::Agent::config_builder()
            // Local models on small machines can take minutes.
            .timeout_global(Some(Duration::from_secs(600)))
            .http_status_as_error(false)
            .build()
            .into();
        Client { settings, http, usage: Cell::default() }
    }

    pub fn usage(&self) -> Usage {
        self.usage.get()
    }

    /// Sends the conversation and returns the model's message.
    pub fn chat(&self, messages: &[Value], tools: Option<&Value>) -> Result<Value, ChatError> {
        let fail = |text: String| ChatError { text, refused: false };
        let mut body = json!({"model": self.settings.model, "messages": messages});
        if let Some(tools) = tools {
            body["tools"] = tools.clone();
        }
        let url = format!("{}/chat/completions", self.settings.base_url.trim_end_matches('/'));
        let mut waits = BACKOFF.iter();
        let mut response = loop {
            let mut request = self.http.post(&url);
            if let Some(key) = &self.settings.api_key {
                request = request.header("Authorization", &format!("Bearer {key}"));
            }
            let response = request.send_json(&body).map_err(|e| fail(format!("could not reach {url}: {e}")))?;
            match (response.status().as_u16(), waits.next()) {
                (429 | 502 | 503, Some(wait)) => std::thread::sleep(*wait),
                _ => break response,
            }
        };
        let status = response.status().as_u16();
        let text = response.body_mut().read_to_string().map_err(|e| fail(format!("reading the reply failed: {e}")))?;
        if status != 200 {
            let short: String = text.chars().take(500).collect();
            return Err(ChatError {
                text: format!("the server answered {status}: {short}"),
                refused: matches!(status, 400 | 404 | 422 | 501),
            });
        }
        let reply: Value = serde_json::from_str(&text).map_err(|e| fail(format!("the server did not send JSON: {e}")))?;
        let mut usage = self.usage.get();
        usage.requests += 1;
        usage.tokens_in += reply["usage"]["prompt_tokens"].as_u64().unwrap_or(0);
        usage.tokens_out += reply["usage"]["completion_tokens"].as_u64().unwrap_or(0);
        self.usage.set(usage);

        if reply["choices"][0]["finish_reason"] == "length" {
            return Err(fail("the model ran out of output tokens before finishing".into()));
        }
        let message = reply["choices"][0]["message"].clone();
        if message.is_object() { Ok(message) } else { Err(fail("the server's reply has no message in it".into())) }
    }
}
