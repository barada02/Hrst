use hrst_doc::*;
use hrst_solve::*;

fn program() -> Program {
    serde_json::from_str(
        r#"{
        "plot": {"width_m": 14, "depth_m": 14},
        "rooms": [
            {"name": "Hall", "kind": "hall", "area_m2": 7},
            {"name": "Living", "kind": "living", "area_m2": 24, "side": "south"},
            {"name": "Kitchen", "kind": "kitchen", "area_m2": 11, "side": "east"},
            {"name": "Main bedroom", "kind": "bedroom", "area_m2": 14},
            {"name": "Ensuite", "kind": "bathroom", "area_m2": 4.5, "private_to": "Main bedroom"},
            {"name": "Bedroom 2", "kind": "bedroom", "area_m2": 11},
            {"name": "Bathroom", "kind": "bathroom", "area_m2": 5}
        ],
        "links": [{"a": "Living", "b": "Kitchen", "kind": "open"}]
    }"#,
    )
    .unwrap()
}

fn solved() -> (Program, Building) {
    let p = program();
    let mut layouts = solve(&p, &Config::default()).unwrap();
    let best = layouts.remove(0);
    let failures: Vec<_> = best.report.failures().collect();
    assert!(failures.is_empty(), "{failures:#?}");
    (p, best.building)
}

fn fails(p: &Program, b: &Building, rule: &str) -> bool {
    check(p, b).failures().any(|c| c.rule == rule)
}

#[test]
fn same_seed_gives_same_building() {
    let json = || serde_json::to_string(&solved().1).unwrap();
    assert_eq!(json(), json());
}

#[test]
fn checker_notices_sabotage() {
    let (p, good) = solved();

    let mut b = good.clone();
    b.storeys[0].openings.retain(|o| o.kind != OpeningKind::Door);
    assert!(fails(&p, &b, "reachable") && fails(&p, &b, "private room"));

    let mut b = good.clone();
    b.storeys[0].openings.retain(|o| o.kind != OpeningKind::Window);
    assert!(fails(&p, &b, "daylight"));

    let mut b = good.clone();
    b.storeys[0].openings.retain(|o| o.kind != OpeningKind::Passage);
    assert!(fails(&p, &b, "connection"));

    let mut b = good.clone();
    b.storeys[0].openings.retain(|o| o.kind != OpeningKind::FrontDoor);
    assert!(fails(&p, &b, "front door") && fails(&p, &b, "reachable"));

    let mut b = good.clone();
    b.storeys[0].openings[0].offset = -500;
    assert!(fails(&p, &b, "openings fit"));

    let mut b = good.clone();
    b.setback = 5000;
    assert!(fails(&p, &b, "fits plot"));

    let mut b = good.clone();
    b.storeys[0].walls.pop();
    assert!(fails(&p, &b, "every room enclosed"));

    let mut b = good.clone();
    for v in &mut b.storeys[0].vertices {
        v.x *= 2;
    }
    assert!(fails(&p, &b, "room area"));

    // A wall running corner to corner across the whole house.
    let mut b = good.clone();
    let s = &mut b.storeys[0];
    let lo = (0..s.vertices.len()).min_by_key(|&i| s.vertices[i].x + s.vertices[i].y).unwrap();
    let hi = (0..s.vertices.len()).max_by_key(|&i| s.vertices[i].x + s.vertices[i].y).unwrap();
    s.walls.push(Wall { id: 999, a: lo, b: hi, thickness: 120 });
    assert!(fails(&p, &b, "no overlaps"));

    let mut wrong = p.clone();
    wrong.rooms[2].side = Some(Place::West);
    wrong.rooms[1].side = Some(Place::West);
    wrong.rooms[3].side = Some(Place::West);
    wrong.rooms[5].side = Some(Place::West);
    assert!(fails(&wrong, &good, "orientation"));
}

#[test]
fn impossible_programs_are_refused_with_a_reason() {
    let mut p = program();
    p.plot.width_m = 8.0;
    p.plot.depth_m = 9.0;
    let errors = solve(&p, &Config::default()).unwrap_err();
    assert!(errors[0].contains("impossible"), "{errors:?}");
}

#[test]
fn corners_and_keeping_apart() {
    let mut p = program();
    p.rooms[2].side = Some(Place::SouthEast);
    p.links.push(LinkSpec { a: "Bathroom".into(), b: "Kitchen".into(), kind: LinkKind::Apart });
    let layouts = solve(&p, &Config::default()).unwrap();
    assert!(layouts.iter().all(|l| l.report.passed()));
    let good = &layouts[0].building;

    // The same house must fail once the wishes are turned around.
    let mut wrong = p.clone();
    wrong.rooms[2].side = Some(Place::NorthWest);
    assert!(fails(&wrong, good, "orientation"));
    let mut wrong = p.clone();
    wrong.links = vec![LinkSpec { a: "Living".into(), b: "Kitchen".into(), kind: LinkKind::Apart }];
    assert!(fails(&wrong, good, "connection"));

    p.links.push(LinkSpec { a: "Kitchen".into(), b: "Bathroom".into(), kind: LinkKind::Door });
    assert!(solve(&p, &Config::default()).unwrap_err()[0].contains("together and apart"));
}

#[test]
fn a_replay_ends_at_the_layout() {
    let p = program();
    let quiet = solve(&p, &Config::default()).unwrap();
    let traced = solve(&p, &Config { trace: 20, ..Config::default() }).unwrap();
    assert!(quiet[0].trace.is_empty() && quiet.len() == traced.len());
    for (a, b) in quiet.iter().zip(&traced) {
        // Watching changes nothing.
        assert_eq!(serde_json::to_string(&a.building).unwrap(), serde_json::to_string(&b.building).unwrap());
        assert_eq!(b.trace.len(), 21);
        let s = &b.building.storeys[0];
        let last = b.trace.last().unwrap();
        for (room, tile) in s.rooms.iter().zip(last) {
            assert_eq!((room.anchor.x, room.anchor.y), ((tile.x0 + tile.x1) / 2, (tile.y0 + tile.y1) / 2));
        }
    }
}
