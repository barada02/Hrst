//! Runs the agent against a scripted server, so no real model is needed.

use hrst_agent::*;
use hrst_solve::Config;
use serde_json::{Value, json};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::thread::JoinHandle;

/// Serves the given replies in order and returns the requests it received.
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
            assert!(head.starts_with("POST /v1/chat/completions "), "{head}");
            assert!(head.contains("Bearer secret"), "{head}");
            let mut body = vec![0; length];
            reader.read_exact(&mut body).unwrap();
            seen.push(serde_json::from_slice(&body).unwrap());
            let text = reply.to_string();
            write!(
                reader.get_mut(),
                "HTTP/1.1 {status} X\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{text}",
                text.len()
            )
            .unwrap();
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
