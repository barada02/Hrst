//! Talks to any server that follows OpenAI's chat interface.

use crate::env::Env;
use serde_json::{Value, json};
use std::cell::Cell;
use std::fmt;
use std::io::{BufRead, BufReader, Read};
use std::time::{Duration, Instant};

/// Where to find the model. Works with any OpenAI-compatible server.
///
/// Has no `Debug` on purpose, so the key cannot end up in a log.
#[derive(Clone, Default, PartialEq)]
pub struct Settings {
    /// For example `https://api.openai.com/v1` or `http://localhost:11434/v1`.
    pub base_url: String,
    pub model: String,
    /// Local servers usually need none.
    pub api_key: Option<String>,
}

impl Settings {
    /// Reads `HRST_BASE_URL`, `HRST_MODEL` and `HRST_API_KEY` from the
    /// environment, or from a `.env` file in this folder or one above it.
    pub fn from_env() -> Result<Settings, String> {
        let env = Env::load();
        let need = |name: &str| env.get(name).ok_or(format!("{name} is not set"));
        Ok(Settings {
            base_url: need("HRST_BASE_URL")?,
            model: need("HRST_MODEL")?,
            api_key: env.get("HRST_API_KEY"),
        })
    }

    /// What is wrong with these settings, if that can be seen without asking the server.
    pub fn problem(&self) -> Option<&'static str> {
        let url = self.base_url.trim();
        if url.is_empty() {
            Some("the server address is empty")
        } else if !url.starts_with("http://") && !url.starts_with("https://") {
            Some("the server address must start with http:// or https://")
        } else if self.model.trim().is_empty() {
            Some("no model is chosen")
        } else {
            None
        }
    }
}

pub struct Client {
    settings: Settings,
    http: ureq::Agent,
    usage: Cell<Usage>,
    streaming: Cell<Streaming>,
}

/// How much of the streaming interface the server understands.
#[derive(Clone, Copy, PartialEq)]
enum Streaming {
    WithUsage,
    Plain,
    Off,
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

/// A part of the reply, while the model is still writing it.
pub enum Piece<'a> {
    /// The newest bit of its reasoning.
    Thinking(&'a str),
    /// The newest bit of its answer.
    Words(&'a str),
    /// The arguments of its latest tool call, from the start up to now.
    Arguments(&'a str),
}

/// What a short test of the connection showed.
#[derive(Clone, Copy, Debug)]
pub struct Probe {
    pub seconds: f32,
    /// The model can call tools. Hrst also works without, but less well.
    pub tools: bool,
    /// The reply arrives while it is being written, not all at once.
    pub streams: bool,
}

/// Waits before trying again when the server is busy.
const BACKOFF: [Duration; 3] = [Duration::from_secs(1), Duration::from_secs(4), Duration::from_secs(12)];
/// No honest reply is longer than this.
const LONGEST: u64 = 20_000_000;
/// The error text when `on_piece` asked to stop.
pub const STOPPED: &str = "stopped";

#[derive(Debug)]
pub struct ChatError {
    pub text: String,
    /// The server understood us but did not accept the request.
    pub refused: bool,
}

fn fail(text: impl Into<String>) -> ChatError {
    ChatError { text: text.into(), refused: false }
}

impl Client {
    pub fn new(settings: Settings) -> Client {
        let http = ureq::Agent::config_builder()
            // Local models on small machines can take minutes.
            .timeout_global(Some(Duration::from_secs(600)))
            // But a wrong address should not.
            .timeout_connect(Some(Duration::from_secs(20)))
            .http_status_as_error(false)
            .build()
            .into();
        Client { settings, http, usage: Cell::default(), streaming: Cell::new(Streaming::WithUsage) }
    }

    pub fn usage(&self) -> Usage {
        self.usage.get()
    }

    fn url(&self, end: &str) -> String {
        // People also paste the full address of the chat endpoint.
        let base = self.settings.base_url.trim().trim_end_matches('/');
        let base = base.trim_end_matches("/chat/completions");
        format!("{base}/{end}")
    }

    fn signed<B>(&self, request: ureq::RequestBuilder<B>) -> ureq::RequestBuilder<B> {
        match &self.settings.api_key {
            Some(key) => request.header("Authorization", &format!("Bearer {key}")),
            None => request,
        }
    }

    /// Sends the conversation and returns the model's message.
    ///
    /// `on_piece` sees the reply while it is written. If it returns false, the
    /// call is dropped and the error text is [`STOPPED`].
    pub fn chat(
        &self,
        messages: &[Value],
        tools: Option<&Value>,
        on_piece: &mut dyn FnMut(Piece) -> bool,
    ) -> Result<Value, ChatError> {
        loop {
            let used = self.streaming.get();
            match self.chat_once(messages, tools, on_piece) {
                // Some servers refuse the newer streaming options, and say so by name.
                Err(e) if e.refused && used != Streaming::Off && e.text.to_lowercase().contains("stream") => {
                    self.streaming.set(if used == Streaming::WithUsage { Streaming::Plain } else { Streaming::Off });
                }
                answer => return answer,
            }
        }
    }

    fn chat_once(
        &self,
        messages: &[Value],
        tools: Option<&Value>,
        on_piece: &mut dyn FnMut(Piece) -> bool,
    ) -> Result<Value, ChatError> {
        let mut body = json!({"model": self.settings.model.trim(), "messages": messages});
        if let Some(tools) = tools {
            body["tools"] = tools.clone();
        }
        if self.streaming.get() != Streaming::Off {
            body["stream"] = json!(true);
        }
        if self.streaming.get() == Streaming::WithUsage {
            body["stream_options"] = json!({"include_usage": true});
        }
        let url = self.url("chat/completions");
        let mut waits = BACKOFF.iter();
        let mut response = loop {
            let request = self.signed(self.http.post(&url));
            let response = request.send_json(&body).map_err(|e| fail(format!("could not reach {url}: {e}")))?;
            match (response.status().as_u16(), waits.next()) {
                (429 | 502 | 503, Some(wait)) => std::thread::sleep(*wait),
                _ => break response,
            }
        };
        let status = response.status().as_u16();
        if status != 200 {
            let text = response.body_mut().read_to_string().unwrap_or_default();
            return Err(ChatError { text: explain(status, &text), refused: matches!(status, 400 | 404 | 422 | 501) });
        }

        let broken = |e: std::io::Error| fail(format!("reading the reply failed: {e}"));
        let mut reader = BufReader::new(response.body_mut().as_reader());
        let reply = if is_stream(&mut reader).map_err(broken)? {
            read_stream(&mut reader, on_piece)?
        } else {
            let mut text = String::new();
            reader.take(LONGEST).read_to_string(&mut text).map_err(broken)?;
            let reply: Value =
                serde_json::from_str(&text).map_err(|e| fail(format!("the server did not send JSON: {e}")))?;
            announce(&reply["choices"][0]["message"], on_piece)?;
            reply
        };

        let mut usage = self.usage.get();
        usage.requests += 1;
        usage.tokens_in += reply["usage"]["prompt_tokens"].as_u64().unwrap_or(0);
        usage.tokens_out += reply["usage"]["completion_tokens"].as_u64().unwrap_or(0);
        self.usage.set(usage);

        if reply["choices"][0]["finish_reason"] == "length" {
            return Err(fail("the model ran out of output tokens before finishing"));
        }
        let mut message = reply["choices"][0]["message"].clone();
        let Some(fields) = message.as_object_mut() else {
            return Err(fail("the server's reply has no message in it"));
        };
        // Sending an empty list or a call without an id back is refused later on.
        if fields.get("tool_calls").and_then(Value::as_array).is_some_and(|calls| calls.is_empty()) {
            fields.remove("tool_calls");
        }
        for (i, call) in fields.get_mut("tool_calls").and_then(Value::as_array_mut).into_iter().flatten().enumerate() {
            if call["id"].as_str().is_none_or(str::is_empty) {
                call["id"] = json!(format!("call_{i}"));
            }
        }
        Ok(message)
    }

    /// Sends the smallest possible request, to see whether the settings work.
    pub fn probe(&self) -> Result<Probe, String> {
        let tools = json!([{"type": "function", "function": {
            "name": "ready",
            "description": "Say that you are ready.",
            "parameters": {"type": "object", "additionalProperties": false, "required": ["ready"],
                "properties": {"ready": {"type": "boolean"}}}}}]);
        let ask = [json!({"role": "user", "content": "Call the tool 'ready' with ready set to true. Write nothing else."})];
        let start = Instant::now();
        let mut pieces = 0;
        let mut offered = Some(&tools);
        let message = loop {
            let answer = self.chat(&ask, offered, &mut |_| {
                pieces += 1;
                true
            });
            match answer {
                Err(e) if e.refused && offered.is_some() => offered = None,
                answer => break answer.map_err(|e| e.text)?,
            }
        };
        Ok(Probe {
            seconds: start.elapsed().as_secs_f32(),
            tools: message["tool_calls"].is_array(),
            streams: pieces > 1,
        })
    }

    /// The names of the models the server offers.
    pub fn models(&self) -> Result<Vec<String>, String> {
        let url = self.url("models");
        let mut response =
            self.signed(self.http.get(&url)).call().map_err(|e| format!("could not reach {url}: {e}"))?;
        let status = response.status().as_u16();
        let text = response.body_mut().read_to_string().map_err(|e| format!("reading the reply failed: {e}"))?;
        if status != 200 {
            return Err(explain(status, &text));
        }
        let reply: Value = serde_json::from_str(&text).map_err(|e| format!("the server did not send JSON: {e}"))?;
        let list = [&reply["data"], &reply["models"], &reply].into_iter().find_map(Value::as_array);
        let mut names: Vec<String> = list
            .ok_or("the server did not send a list of models")?
            .iter()
            .filter_map(|m| m["id"].as_str().or(m["name"].as_str()).map(String::from))
            .collect();
        names.sort();
        names.dedup();
        Ok(names)
    }
}

/// An error answer in plain words, with what the server itself said.
fn explain(status: u16, body: &str) -> String {
    let what = match status {
        401 | 403 => "the server did not accept the API key",
        404 => "the server does not know this address or model",
        429 => "the server says you have reached your limit",
        500..=599 => "the server has a problem",
        _ => "the server refused the request",
    };
    let said = match serde_json::from_str::<Value>(body) {
        Ok(v) => error_text(&v),
        Err(_) => body.trim().to_string(),
    };
    let short: String = said.chars().take(500).collect();
    format!("{what} ({status}): {short}")
}

/// Finds the message in an error object. Every server has its own shape.
fn error_text(v: &Value) -> String {
    let places = [&v["error"]["message"], &v["error"], &v["message"], &v["detail"], v];
    places.iter().find_map(|v| v.as_str()).map_or_else(|| v.to_string(), String::from)
}

/// Servers do not label streams reliably, so look at how the reply starts.
fn is_stream(reader: &mut impl BufRead) -> std::io::Result<bool> {
    loop {
        let seen = reader.fill_buf()?;
        if seen.is_empty() {
            return Ok(false);
        }
        if let Some(first) = seen.iter().find(|b| !b.is_ascii_whitespace()) {
            // The fields of a stream: "data:", "event:", "id:", "retry:" and ":" for comments.
            return Ok(b"deir:".contains(first));
        }
        let blank = seen.len();
        reader.consume(blank);
    }
}

#[derive(Default)]
struct Call {
    id: String,
    name: String,
    arguments: String,
}

/// Puts a streamed reply together, in the shape of an ordinary one.
fn read_stream(reader: &mut impl BufRead, on_piece: &mut dyn FnMut(Piece) -> bool) -> Result<Value, ChatError> {
    let (mut words, mut thinking, mut thinking_field) = (String::new(), String::new(), "reasoning_content");
    let mut calls: Vec<Call> = vec![];
    let (mut finish, mut usage, mut done) = (Value::Null, Value::Null, false);
    let mut line = vec![];
    while !done {
        line.clear();
        let size = reader.read_until(b'\n', &mut line).map_err(|e| fail(format!("the connection broke: {e}")))?;
        if size == 0 {
            break;
        }
        let text = String::from_utf8_lossy(&line);
        let Some(data) = text.trim().strip_prefix("data:").map(str::trim) else { continue };
        if data == "[DONE]" {
            done = true;
            continue;
        }
        if data.is_empty() {
            continue;
        }
        let chunk: Value =
            serde_json::from_str(data).map_err(|e| fail(format!("the server sent a broken reply: {e}")))?;
        if chunk.get("error").is_some_and(|e| !e.is_null()) {
            return Err(fail(format!("the server stopped with an error: {}", error_text(&chunk))));
        }
        if chunk["usage"].is_object() {
            usage = chunk["usage"].clone();
        }
        let choice = &chunk["choices"][0];
        if choice["finish_reason"].is_string() {
            finish = choice["finish_reason"].clone();
        }

        let delta = &choice["delta"];
        let mut go_on = true;
        let some_text = |v: &Value| v.as_str().filter(|s| !s.is_empty()).map(String::from);
        for field in ["reasoning_content", "reasoning"] {
            if let Some(piece) = some_text(&delta[field]) {
                thinking_field = field;
                thinking += &piece;
                go_on &= on_piece(Piece::Thinking(&piece));
                break;
            }
        }
        if let Some(piece) = some_text(&delta["content"]) {
            words += &piece;
            go_on &= on_piece(Piece::Words(&piece));
        }
        for part in delta["tool_calls"].as_array().into_iter().flatten() {
            let id = some_text(&part["id"]);
            // Calls are numbered, but some servers forget to.
            let i = match part["index"].as_u64() {
                Some(i) => i as usize,
                None if id.is_some() => calls.len(),
                None => calls.len().saturating_sub(1),
            };
            if i > 31 {
                continue;
            }
            if calls.len() <= i {
                calls.resize_with(i + 1, Call::default);
            }
            let call = &mut calls[i];
            if let Some(id) = id {
                call.id = id;
            }
            if let Some(name) = some_text(&part["function"]["name"]) {
                call.name = name;
            }
            match &part["function"]["arguments"] {
                Value::String(s) => call.arguments += s,
                Value::Null => {}
                whole => call.arguments = whole.to_string(),
            }
            go_on &= on_piece(Piece::Arguments(&call.arguments));
        }
        if !go_on {
            return Err(fail(STOPPED));
        }
    }
    if !done && finish.is_null() {
        return Err(fail("the connection closed before the reply was finished"));
    }

    let mut message = json!({"role": "assistant", "content": if words.is_empty() { Value::Null } else { json!(words) }});
    if !thinking.is_empty() {
        message[thinking_field] = json!(thinking);
    }
    if !calls.is_empty() {
        let calls = calls.iter().map(|c| {
            json!({"id": c.id, "type": "function", "function": {"name": c.name, "arguments": c.arguments}})
        });
        message["tool_calls"] = calls.collect();
    }
    Ok(json!({"choices": [{"message": message, "finish_reason": finish}], "usage": usage}))
}

/// Reports a reply that came all at once as if it had been streamed.
fn announce(message: &Value, on_piece: &mut dyn FnMut(Piece) -> bool) -> Result<(), ChatError> {
    let mut go_on = true;
    if let Some(text) = message["reasoning_content"].as_str().or(message["reasoning"].as_str()) {
        go_on &= on_piece(Piece::Thinking(text));
    }
    if let Some(text) = message["content"].as_str() {
        go_on &= on_piece(Piece::Words(text));
    }
    if let Some(text) = message["tool_calls"][0]["function"]["arguments"].as_str() {
        go_on &= on_piece(Piece::Arguments(text));
    }
    if go_on { Ok(()) } else { Err(fail(STOPPED)) }
}
