mod bench;

use hrst_agent::{Client, Event, Outcome, Settings, design};
use hrst_doc::Program;
use hrst_solve::{Config, Layout, solve};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

const HELP: &str = "\
Hrst on the command line: from a written brief to a floor plan and a 3D model.

  hrst design \"<brief>\"     Ask the AI for a room program, then lay it out
  hrst solve <program.json>  Lay out a room program (no AI needed)
  hrst bench                 Lay out the benchmark programs (no AI needed)
  hrst bench --live          Run the benchmark briefs through the AI

Options:
  --out <dir>      Where to write files (default: out)
  --options <n>    Different layouts to produce (default: 3)
  --seed <n>       Change this to get other layouts (default: 1)
  --only <id>      Run one benchmark brief

The AI is any OpenAI-compatible server, set with environment variables
or in a .env file:
  HRST_BASE_URL    for example https://api.openai.com/v1 or http://localhost:11434/v1
  HRST_MODEL       the model's name
  HRST_API_KEY     leave unset if the server needs none";

struct Args {
    words: Vec<String>,
    out: PathBuf,
    live: bool,
    only: Option<String>,
    config: Config,
}

fn parse_args() -> Result<Args, String> {
    let mut a =
        Args { words: vec![], out: "out".into(), live: false, only: None, config: Config::default() };
    let mut it = std::env::args().skip(1);
    while let Some(word) = it.next() {
        let mut value = || it.next().ok_or(format!("{word} needs a value"));
        let number = |v: String| v.parse::<u64>().map_err(|_| format!("'{v}' is not a whole number"));
        match word.as_str() {
            "--out" => a.out = value()?.into(),
            "--options" => a.config.options = number(value()?)?.max(1) as usize,
            "--seed" => a.config.seed = number(value()?)?,
            "--only" => a.only = Some(value()?),
            "--live" => a.live = true,
            "--help" | "-h" => a.words.clear(),
            w if w.starts_with("--") => return Err(format!("unknown option {w}")),
            _ => a.words.push(word),
        }
    }
    Ok(a)
}

fn client() -> Result<Client, String> {
    let settings = Settings::from_env().map_err(|e| format!("{e} (see hrst --help)"))?;
    match settings.problem() {
        Some(problem) => Err(problem.into()),
        None => Ok(Client::new(settings)),
    }
}

fn main() -> ExitCode {
    match run() {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => ExitCode::FAILURE,
        Err(e) => {
            eprintln!("error: {e}");
            ExitCode::FAILURE
        }
    }
}

fn run() -> Result<bool, String> {
    let args = parse_args()?;
    let words: Vec<&str> = args.words.iter().map(String::as_str).collect();
    match words[..] {
        ["design", brief] => run_design(&args, brief),
        ["solve", file] => {
            let text = std::fs::read_to_string(file).map_err(|e| format!("{file}: {e}"))?;
            let program: Program = serde_json::from_str(&text).map_err(|e| format!("{file}: {e}"))?;
            let layouts = solve(&program, &args.config).map_err(|e| e.join("\n       "))?;
            finish(&args.out, &program, &layouts)
        }
        ["bench"] => bench::run(&args.config, &args.out, args.only.as_deref(), args.live.then(client).transpose()?),
        [] => {
            println!("{HELP}");
            Ok(true)
        }
        _ => Err("I did not understand that; see hrst --help (put the brief in quotes)".into()),
    }
}

fn run_design(args: &Args, brief: &str) -> Result<bool, String> {
    let client = client()?;
    let outcome = design(&client, brief, &args.config, |event| match event {
        Event::Asking { attempt } => println!("Asking the model (attempt {attempt})..."),
        Event::Solving { program } => println!("Laying out {} rooms...", program.rooms.len()),
        Event::Rejected { problems } => problems.iter().for_each(|p| println!("  problem: {p}")),
        Event::Thinking(_) | Event::Words(_) | Event::Writing(_) => {}
    })?;
    println!("Used {}", client.usage());
    match outcome {
        Outcome::Designed { program, layouts, .. } => finish(&args.out, &program, &layouts),
        Outcome::Conflict { reason } => {
            println!("The brief cannot be met: {reason}");
            Ok(false)
        }
        Outcome::Said { text } => Err(format!("the model only said: {text}")),
        Outcome::GaveUp { closest: Some((program, layout)), .. } => {
            println!("No layout passes every check. Writing the closest one.");
            finish(&args.out, &program, &[layout])
        }
        Outcome::GaveUp { problems, closest: None } => Err(format!("no usable answer: {}", problems.join("; "))),
    }
}

fn finish(out: &Path, program: &Program, layouts: &[Layout]) -> Result<bool, String> {
    if !program.assumptions.is_empty() {
        println!("Assumed:");
        program.assumptions.iter().for_each(|a| println!("  - {a}"));
    }
    if !program.unsupported.is_empty() {
        println!("NOT DONE, because Hrst cannot do it yet:");
        program.unsupported.iter().for_each(|a| println!("  ! {a}"));
    }
    write(&out.join("program.json"), serde_json::to_string_pretty(program).unwrap().as_bytes())?;
    for (i, layout) in layouts.iter().enumerate() {
        let n = i + 1;
        let failed: Vec<_> = layout.report.failures().collect();
        println!("Option {n}: {} of {} checks pass", layout.report.checks.len() - failed.len(), layout.report.checks.len());
        failed.iter().for_each(|c| println!("  FAILED {}: {}", c.rule, c.detail));
        write_layout(out, &format!("option-{n}"), layout)?;
    }
    println!("Written to {}", out.display());
    Ok(layouts.iter().all(|l| l.report.passed()))
}

/// Writes the building file, floor plan, 3D picture and 3D model.
fn write_layout(out: &Path, name: &str, layout: &Layout) -> Result<(), String> {
    let b = &layout.building;
    let parts = hrst_geom::build(b)?;
    let file = |end: &str| out.join(format!("{name}{end}"));
    write(&file(".json"), serde_json::to_string_pretty(b).unwrap().as_bytes())?;
    write(&file("-plan.svg"), hrst_render::plan_svg(b, 0).as_bytes())?;
    write(&file("-plan.png"), &hrst_render::plan_png(b, 0)?)?;
    write(&file("-view.png"), &hrst_render::view_png(b, &parts, 1100, 800)?)?;
    write(&file(".glb"), &hrst_geom::to_glb(&parts))
}

fn write(path: &Path, data: &[u8]) -> Result<(), String> {
    let fail = |e: std::io::Error| format!("{}: {e}", path.display());
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(fail)?;
    }
    std::fs::write(path, data).map_err(fail)
}
