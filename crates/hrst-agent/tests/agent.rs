//! Runs the agent against a scripted server, so no real model is needed.

use hrst_agent::*;
use hrst_solve::Config;
use serde_json::{Value, json};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::thread::JoinHandle;

/// Serves the given replies in order and returns the requests it received.
/// A reply that is a string is sent as it is, as a stream.
fn serve(replies: Vec<(u16, Value)>) -> (Client, JoinHandle<Vec<Value>>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let base_url = format!("http://{}/v1/", listener.local_addr().unwrap());
    let server = std::thread::spawn(move || {
        let mut seen = vec![];
        for (status, reply) in replies {
            let (stream, _) = listener.accept().unwrap();
            let mut reader = BufReader::new(stream);
            let (mut line, mut length) = (String::new(), 0);
            let mut head = String::new();
            while reader.read_line(&mut line).unwrap() > 2 {
                if let Some(v) = line.to_lowercase().strip_prefix("content-length:") {
                    length = v.trim().parse().unwrap();
                }
                head.push_str(&line);
                line.clear();
            }
            assert!(head.starts_with("POST /v1/chat/completions ") || head.starts_with("GET /v1/models "), "{head}");
            assert!(head.contains("Bearer secret"), "{head}");
            let mut body = vec![0; length];
            reader.read_exact(&mut body).unwrap();
            seen.push(serde_json::from_slice(&body).unwrap_or_default());
            let (kind, text) = match &reply {
                Value::String(s) => ("text/event-stream", s.clone()),
                other => ("application/json", other.to_string()),
            };
            // The client may hang up on purpose, so a failed write is fine.
            let _ = write!(
                reader.get_mut(),
                "HTTP/1.1 {status} X\r\nContent-Type: {kind}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{text}",
                text.len()
            );
        }
        seen
    });
    let settings = Settings { base_url, model: "test".into(), api_key: Some("secret".into()) };
    (Client::new(settings), server)
}

fn program(living: f32) -> Value {
    json!({
        "plot": {"width_m": 12, "depth_m": 10},
        "rooms": [
            {"name": "Living", "kind": "living", "area_m2": living},
            {"name": "Bedroom", "kind": "bedroom", "area_m2": 12},
            {"name": "Bathroom", "kind": "bathroom", "area_m2": 5}
        ]
    })
}

fn call(name: &str, args: Value) -> (u16, Value) {
    (200, json!({"choices": [{"message": {"role": "assistant", "content": null, "tool_calls": [
        {"id": "c1", "type": "function", "function": {"name": name, "arguments": args.to_string()}}]}}]}))
}

fn say(text: String) -> (u16, Value) {
    (200, json!({"choices": [{"message": {"role": "assistant", "content": text}}]}))
}

/// A streamed reply, one line for each delta.
fn stream(deltas: &[Value], end: &str) -> (u16, Value) {
    let lines: String =
        deltas.iter().map(|d| format!("data: {}\n\n", json!({"choices": [{"index": 0, "delta": d}]}))).collect();
    (200, json!(format!(": hello\n\n{lines}{end}")))
}

const END: &str = "data: {\"choices\": [{\"delta\": {}, \"finish_reason\": \"stop\"}]}\n\n\
                   data: {\"choices\": [], \"usage\": {\"prompt_tokens\": 7, \"completion_tokens\": 3}}\n\ndata: [DONE]\n\n";

fn run(client: &Client) -> Result<Outcome, String> {
    design(client, "a small house", &Config::default(), |_| {})
}

#[test]
fn designs_from_a_tool_call() {
    let (client, server) = serve(vec![call("submit_program", program(22.0))]);
    let Ok(Outcome::Designed { layouts, attempts, .. }) = run(&client) else { panic!() };
    assert!(attempts == 1 && layouts.iter().all(|l| l.report.passed()));
    let seen = server.join().unwrap();
    assert_eq!(seen[0]["messages"][1]["content"], "a small house");
    assert_eq!(seen[0]["tools"][0]["function"]["name"], "submit_program");
}

#[test]
fn explains_failures_and_accepts_a_fix() {
    let mut typo = program(22.0);
    typo["rooms"][0]["kind"] = json!("lounge");
    let (client, server) = serve(vec![
        call("submit_program", typo),
        call("submit_program", program(200.0)),
        call("submit_program", program(22.0)),
    ]);
    let Ok(Outcome::Designed { attempts, .. }) = run(&client) else { panic!() };
    assert_eq!(attempts, 3);
    let seen = server.join().unwrap();
    let feedback = |i: usize| seen[i]["messages"].as_array().unwrap().last().unwrap().clone();
    assert_eq!((&feedback(1)["role"], &feedback(1)["tool_call_id"]), (&json!("tool"), &json!("c1")));
    assert!(feedback(1)["content"].as_str().unwrap().contains("lounge"));
    assert!(feedback(2)["content"].as_str().unwrap().contains("impossible"));
}

#[test]
fn works_without_tool_support() {
    let (client, server) = serve(vec![
        (400, json!({"error": "tools are not supported"})),
        say(format!("Here you go:\n```json\n{}\n```", program(22.0))),
    ]);
    assert!(matches!(run(&client), Ok(Outcome::Designed { .. })));
    let seen = server.join().unwrap();
    assert!(seen[1].get("tools").is_none());
    assert!(seen[1]["messages"][0]["content"].as_str().unwrap().contains("area_m2"));
}

#[test]
fn passes_on_a_conflict() {
    let (client, _server) = serve(vec![call("report_conflict", json!({"reason": "too small"}))]);
    assert!(matches!(run(&client), Ok(Outcome::Conflict { reason }) if reason == "too small"));
}

#[test]
fn gives_up_eventually() {
    let (client, _server) = serve((0..4).map(|_| say("I like houses.".into())).collect());
    assert!(matches!(run(&client), Ok(Outcome::GaveUp { closest: None, .. })));
}

#[test]
fn waits_for_a_busy_server_and_counts_tokens() {
    let mut good = call("submit_program", program(22.0));
    good.1["usage"] = json!({"prompt_tokens": 900, "completion_tokens": 200});
    let (client, _server) = serve(vec![(429, json!({})), good]);
    assert!(matches!(run(&client), Ok(Outcome::Designed { attempts: 1, .. })));
    assert_eq!(client.usage(), Usage { requests: 1, tokens_in: 900, tokens_out: 200 });
}

#[test]
fn reports_server_errors() {
    let (client, _server) = serve(vec![(401, json!({"error": "bad key"}))]);
    let Err(e) = run(&client) else { panic!() };
    assert!(e.contains("401") && e.contains("bad key") && !e.contains("secret"), "{e}");
}

#[test]
fn follows_a_reply_while_it_is_written() {
    let args = program(22.0).to_string();
    let (a, b) = args.split_at(args.find("Bedroom").unwrap());
    let part = |f: Value| json!({"tool_calls": [{"index": 0, "id": f["id"], "function": f["function"]}]});
    let (client, _server) = serve(vec![stream(
        &[
            json!({"role": "assistant", "reasoning_content": "Two "}),
            json!({"reasoning_content": "rooms."}),
            json!({"content": "Here is "}),
            json!({"content": "your house."}),
            part(json!({"id": "c1", "function": {"name": "submit_program", "arguments": ""}})),
            part(json!({"function": {"arguments": a}})),
            part(json!({"function": {"arguments": b}})),
        ],
        END,
    )]);
    let (mut thinking, mut words, mut rooms) = (String::new(), String::new(), vec![]);
    let outcome = Session::default().send(&client, "a house", None, &Config::default(), &mut |event| {
        match event {
            Event::Thinking(t) => thinking += t,
            Event::Words(t) => words += t,
            Event::Writing(t) => rooms.push(rooms_so_far(t).len()),
            _ => {}
        }
        true
    });
    assert!(matches!(outcome, Ok(Outcome::Designed { attempts: 1, .. })));
    assert_eq!((thinking.as_str(), words.as_str()), ("Two rooms.", "Here is your house."));
    // The first room is known before the reply is complete.
    assert_eq!(rooms, [0, 1, 3]);
    assert_eq!(client.usage(), Usage { requests: 1, tokens_in: 7, tokens_out: 3 });
}

#[test]
fn a_reply_that_breaks_off_is_an_error() {
    let (client, _server) = serve(vec![stream(&[json!({"content": "Here is "})], "")]);
    assert!(run(&client).is_err_and(|e| e.contains("before the reply was finished")));
}

#[test]
fn does_without_the_streaming_options_a_server_refuses() {
    let (client, server) = serve(vec![
        (400, json!({"error": {"message": "Unknown field: stream_options"}})),
        (400, json!({"error": {"message": "streaming is not possible here"}})),
        call("submit_program", program(22.0)),
    ]);
    assert!(matches!(run(&client), Ok(Outcome::Designed { .. })));
    let seen = server.join().unwrap();
    assert!(seen[1].get("stream_options").is_none() && seen[1]["stream"] == true);
    // The tools were never the problem, so they stay.
    assert!(seen[2].get("stream").is_none() && seen[2].get("tools").is_some());
}

#[test]
fn a_conversation_knows_what_is_on_the_screen() {
    let (client, server) = serve(vec![
        call("submit_program", program(200.0)),
        call("submit_program", program(22.0)),
        say("Yes, it gets morning sun.".into()),
        call("submit_program", program(26.0)),
    ]);
    let config = Config::default();
    let mut session = Session::resume(vec!["I like big windows".into()]);
    let mut send = |text: &str, screen: Option<Screen>| {
        session.send(&client, text, screen, &config, &mut |_| true).unwrap()
    };
    let Outcome::Designed { program, layouts, .. } = send("a small house", None) else { panic!() };
    let screen = Screen { program: &program, building: &layouts[0].building, selected: Some(0) };
    assert!(matches!(send("is it sunny?", Some(screen)), Outcome::Said { text } if text.contains("sun")));
    assert!(matches!(send("make this bigger", Some(screen)), Outcome::Designed { .. }));

    let seen = server.join().unwrap();
    let roles = |i: usize| -> Vec<String> {
        seen[i]["messages"].as_array().unwrap().iter().map(|m| m["role"].as_str().unwrap().into()).collect()
    };
    // The failed first attempt is not carried along.
    assert_eq!(roles(3), ["system", "user", "assistant", "tool", "user", "assistant", "user"]);
    let text = |i: usize| seen[3]["messages"][i]["content"].as_str().unwrap();
    assert!(text(1).contains("I like big windows") && text(1).contains("a small house"));
    // Only the newest message describes the screen.
    assert_eq!(text(4), "is it sunny?");
    assert!(text(6).starts_with("make this bigger") && text(6).contains("clicked on: Living"), "{}", text(6));
}

#[test]
fn stops_when_asked() {
    let (client, _server) = serve(vec![stream(&[json!({"content": "Here is "}), json!({"content": "your"})], END)]);
    let mut session = Session::default();
    let outcome = session.send(&client, "a house", None, &Config::default(), &mut |e| !matches!(e, Event::Words(_)));
    assert!(outcome.is_err_and(|e| e == STOPPED));
}

#[test]
fn tests_the_connection_and_lists_models() {
    let (client, _server) = serve(vec![
        call("ready", json!({"ready": true})),
        (200, json!({"data": [{"id": "b"}, {"id": "a"}, {"id": "b"}]})),
    ]);
    let probe = client.probe().unwrap();
    assert!(probe.tools && !probe.streams);
    assert_eq!(client.models().unwrap(), ["a", "b"]);
}
