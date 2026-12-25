//! Reads a room program that is still being written, to show rooms as they appear.

use hrst_doc::RoomSpec;

/// The rooms that are complete so far.
pub fn rooms_so_far(partial: &str) -> Vec<RoomSpec> {
    let Some(key) = partial.find("\"rooms\"") else { return vec![] };
    let Some(list) = partial[key..].find('[') else { return vec![] };
    let list = &partial[key + list + 1..];

    let mut rooms = vec![];
    let (mut depth, mut start) = (0, 0);
    let (mut in_text, mut escaped) = (false, false);
    for (i, c) in list.char_indices() {
        if in_text {
            match c {
                _ if escaped => escaped = false,
                '\\' => escaped = true,
                '"' => in_text = false,
                _ => {}
            }
            continue;
        }
        match c {
            '"' => in_text = true,
            '{' => {
                if depth == 0 {
                    start = i;
                }
                depth += 1;
            }
            '}' => {
                depth -= 1;
                if depth == 0 {
                    rooms.extend(serde_json::from_str::<RoomSpec>(&list[start..=i]));
                }
            }
            ']' if depth == 0 => break,
            _ => {}
        }
        if depth < 0 {
            break;
        }
    }
    rooms
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_only_finished_rooms() {
        let whole = r#"{"plot": {"width_m": 10}, "rooms": [
            {"name": "Living } [\"big\"]", "kind": "living", "area_m2": 20},
            {"name": "Kitchen", "kind": "kitchen", "area_m2": 9, "side": "east"}],
            "links": [{"a": "x", "b": "y", "kind": "door"}]}"#;
        // Whatever has arrived, it never fails and never goes back.
        let mut before = 0;
        for end in (0..=whole.len()).filter(|&i| whole.is_char_boundary(i)) {
            let now = rooms_so_far(&whole[..end]).len();
            assert!(now >= before && now <= 2);
            before = now;
        }
        let rooms = rooms_so_far(whole);
        assert_eq!((rooms.len(), rooms[0].name.as_str()), (2, "Living } [\"big\"]"));
        assert_eq!(rooms_so_far(&whole[..whole.find("Kitchen").unwrap()]).len(), 1);
    }
}
