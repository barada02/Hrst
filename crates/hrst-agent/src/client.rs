use serde_json::{Value, json};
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
}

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
        Client { settings, http }
    }

    /// Sends the conversation and returns the model's message.
    pub fn chat(&self, messages: &[Value], tools: Option<&Value>) -> Result<Value, ChatError> {
        let fail = |text: String| ChatError { text, refused: false };
        let mut body = json!({"model": self.settings.model, "messages": messages});
        if let Some(tools) = tools {
            body["tools"] = tools.clone();
        }
        let url = format!("{}/chat/completions", self.settings.base_url.trim_end_matches('/'));
        let mut request = self.http.post(&url);
        if let Some(key) = &self.settings.api_key {
            request = request.header("Authorization", &format!("Bearer {key}"));
        }
        let mut response = request.send_json(&body).map_err(|e| fail(format!("could not reach {url}: {e}")))?;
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
        let message = reply["choices"][0]["message"].clone();
        if message.is_object() { Ok(message) } else { Err(fail("the server's reply has no message in it".into())) }
    }
}
