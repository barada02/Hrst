//! The benchmark.
//!
//! Every brief has `expect`: what the client asked for, checked on the
//! finished building. It is separate from the room program on purpose, so an
//! AI cannot pass by leaving out the parts it found hard.

use hrst_agent::{Client, Event, Outcome, design};
use hrst_doc::*;
use hrst_solve::{Config, check::Facts, solve};
use serde::Deserialize;
use std::collections::BTreeMap;
use std::path::Path;
use std::time::Instant;

#[derive(Deserialize)]
struct Case {
    id: String,
    brief: String,
    expect: Expect,
    /// A room program written by hand, for testing the solver on its own.
    program: Program,
}

type Pair = (RoomKind, RoomKind);

#[derive(Deserialize, Default)]
#[serde(default, deny_unknown_fields)]
struct Expect {
    /// The right answer is to refuse.
    impossible: bool,
    plot: Option<(f32, f32)>,
    setback: Option<f32>,
    faces_street: Option<Side>,
    count: BTreeMap<RoomKind, usize>,
    /// Some room of this kind has this usable area, within 15%.
    area: BTreeMap<RoomKind, f64>,
    /// Some room of this kind is on this side.
    side: Vec<(RoomKind, Side)>,
    /// Every room of this kind is on this side.
    side_all: Vec<(RoomKind, Side)>,
    door: Vec<Pair>,
    open: Vec<Pair>,
    near: Vec<Pair>,
    /// No two rooms of these kinds touch.
    apart: Vec<Pair>,
    /// The brief asks for something Hrst cannot do, and the client must be told.
    unsupported: bool,
    /// Rooms that open only into a bedroom.
    ensuites: usize,
}

impl Expect {
    fn unmet(&self, program: &Program, b: &Building) -> Vec<String> {
        let s = &b.storeys[0];
        let f = Facts::new(s);
        let of = |k: RoomKind| (0..s.rooms.len()).filter(move |&i| s.rooms[i].kind == k);
        let mut bad = vec![];
        let mut need = |ok: bool, what: String| {
            if !ok {
                bad.push(what);
            }
        };
        need(
            self.unsupported != program.unsupported.is_empty(),
            match self.unsupported {
                true => "client not told what was left out".into(),
                false => format!("wrongly said it cannot do: {}", program.unsupported.join(", ")),
            },
        );
        if let Some((w, d)) = self.plot {
            let got = ((b.plot.x1 - b.plot.x0) as f32 / 1e3, (b.plot.y1 - b.plot.y0) as f32 / 1e3);
            need((got.0 - w).abs() < 0.05 && (got.1 - d).abs() < 0.05, format!("plot is {w} x {d} m"));
        }
        if let Some(v) = self.setback {
            need(b.setback as f32 >= v * 1000.0 - 1.0, format!("{v} m kept free"));
        }
        if let Some(side) = self.faces_street {
            need(b.street == side, format!("street on the {side:?}"));
        }
        for (&k, &n) in &self.count {
            need(of(k).count() == n, format!("{n} x {k}, got {}", of(k).count()));
        }
        for (&k, &a) in &self.area {
            need(of(k).any(|i| (f.area(i) / a - 1.0).abs() <= 0.15), format!("{k} of {a} m2"));
        }
        for &(k, side) in &self.side {
            need(of(k).any(|i| f.faces_side(i, side)), format!("{k} on the {side:?}"));
        }
        for &(k, side) in &self.side_all {
            need(of(k).all(|i| f.faces_side(i, side)), format!("every {k} on the {side:?}"));
        }
        let some = |(x, y): Pair, test: &dyn Fn(usize, usize) -> bool| of(x).any(|i| of(y).any(|j| test(i, j)));
        for &p in &self.door {
            need(some(p, &|i, j| f.ways(i, j).next().is_some()), format!("door {} - {}", p.0, p.1));
        }
        for &p in &self.open {
            let open = |i, j| f.ways(i, j).any(|o| o.kind == OpeningKind::Passage);
            need(some(p, &open), format!("open {} - {}", p.0, p.1));
        }
        for &p in &self.near {
            need(some(p, &|i, j| f.shared_wall(i, j) >= 1000.0), format!("{} next to {}", p.0, p.1));
        }
        for &(x, y) in &self.apart {
            need(!some((x, y), &|i, j| f.shared_wall(i, j) > 0.0), format!("{x} apart from {y}"));
        }
        let private = (0..s.rooms.len())
            .filter(|&i| {
                let into: Vec<_> = (0..s.rooms.len()).filter(|&j| f.ways(i, j).next().is_some()).collect();
                matches!(into[..], [j] if s.rooms[j].kind == RoomKind::Bedroom)
                    && s.rooms[i].kind != RoomKind::Bedroom
            })
            .count();
        need(private >= self.ensuites, format!("{} private rooms off a bedroom, got {private}", self.ensuites));
        bad
    }
}

pub fn run(config: &Config, out: &Path, only: Option<&str>, client: Option<Client>) -> Result<bool, String> {
    let cases: Vec<Case> =
        serde_json::from_str(include_str!("../../../bench/briefs.json")).map_err(|e| format!("briefs.json: {e}"))?;
    let cases: Vec<Case> = cases.into_iter().filter(|c| only.is_none_or(|o| o == c.id)).collect();
    if cases.is_empty() {
        return Err("no benchmark brief has that id".into());
    }
    let dir = out.join("bench");
    let mut passed = 0;
    for case in &cases {
        let start = Instant::now();
        let mut note = String::new();
        let mut broken = false;
        // Ok((program, layouts)) or Err(why it was refused).
        let result = match &client {
            None => match solve(&case.program, config) {
                Ok(l) if l[0].report.passed() => Ok((case.program.clone(), l)),
                Ok(l) => Err(l[0].report.failures().map(|c| format!("{}: {}", c.rule, c.detail)).collect::<Vec<_>>().join("; ")),
                Err(e) => Err(e.join("; ")),
            },
            Some(client) => {
                // Keep everything the model said, to see why a brief failed.
                let mut log = format!("{}\n", case.brief);
                let outcome = design(client, &case.brief, config, |event| match event {
                    Event::Asking { attempt } => log += &format!("\n== attempt {attempt}\n"),
                    Event::Solving { program } => log += &serde_json::to_string_pretty(program).unwrap(),
                    Event::Rejected { problems } => log += &format!("\nrejected:\n{}\n", problems.join("\n")),
                    Event::Words(text) => log += text,
                    Event::Thinking(_) | Event::Writing(_) => {}
                });
                let result = match outcome {
                    Ok(Outcome::Designed { program, layouts, attempts }) => {
                        note = format!("after {attempts} attempt(s)");
                        Ok((program, layouts))
                    }
                    Ok(Outcome::Conflict { reason }) => Err(format!("conflict: {reason}")),
                    Ok(Outcome::Said { text }) => Err(format!("only said: {text}")),
                    Ok(Outcome::GaveUp { problems, .. }) => Err(format!("gave up: {}", problems.join("; "))),
                    // Nothing has worked yet, so this is probably a setup mistake.
                    Err(e) if client.usage().requests == 0 => return Err(e),
                    Err(e) => {
                        broken = true;
                        Err(format!("error: {e}"))
                    }
                };
                if let Err(e) = &result {
                    log += &format!("\n{e}\n");
                }
                super::write(&dir.join(format!("{}-ai.txt", case.id)), log.as_bytes())?;
                result
            }
        };
        let seconds = start.elapsed().as_secs_f32();
        let (ok, detail) = match result {
            Ok((program, layouts)) => {
                super::write_layout(&dir, &case.id, &layouts[0])?;
                // Every option offered must be what the client asked for.
                let mut unmet: Vec<String> = layouts.iter().flat_map(|l| case.expect.unmet(&program, &l.building)).collect();
                unmet.dedup();
                if case.expect.impossible {
                    unmet.push("should have been refused".into());
                }
                let n = layouts.len();
                (unmet.is_empty(), if unmet.is_empty() { format!("{n} option(s) {note}") } else { unmet.join("; ") })
            }
            Err(why) => {
                // Refusing with a reason is also a fair answer to a request Hrst cannot do.
                let told = case.expect.unsupported && why.starts_with("conflict");
                ((case.expect.impossible || told) && !broken, format!("no house: {why}"))
            }
        };
        passed += ok as usize;
        println!("{}  {:<22} {seconds:>5.1}s  {detail}", if ok { "pass" } else { "FAIL" }, case.id);
    }
    println!("\n{passed} of {} passed. Pictures are in {}", cases.len(), dir.display());
    if let Some(client) = &client {
        println!("Used {}", client.usage());
    }
    Ok(passed == cases.len())
}
