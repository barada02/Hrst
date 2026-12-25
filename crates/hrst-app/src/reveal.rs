//! Shows how a new layout was found: the search is played back, then the
//! walls rise. The moments come from the real search (see `Layout::trace`).

use hrst_doc::Rect;

/// Seconds for the search and for the walls.
const SEARCH: f64 = 1.8;
const RISE: f64 = 0.7;

pub struct Reveal {
    start: f64,
    /// Skip the search and only raise the walls.
    short: bool,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Phase {
    /// How far through the search, from 0 to 1.
    Search(f32),
    /// How high the walls are, from 0 to 1.
    Rise(f32),
    Done,
}

impl Reveal {
    pub fn new(now: f64, short: bool) -> Reveal {
        Reveal { start: now, short }
    }

    pub fn phase(&self, now: f64) -> Phase {
        let mut t = (now - self.start).max(0.0);
        if !self.short {
            if t < SEARCH {
                return Phase::Search((t / SEARCH) as f32);
            }
            t -= SEARCH;
        }
        if t >= RISE {
            return Phase::Done;
        }
        // Fast at first, then settling.
        let left = 1.0 - (t / RISE) as f32;
        Phase::Rise(1.0 - left * left * left)
    }
}

/// Where the rooms are at a point of the search, sliding between the moments
/// that were kept. As [x0, y0, x1, y1] in mm.
pub fn rooms_at(trace: &[Vec<Rect>], t: f32) -> Vec<[f32; 4]> {
    let Some(last) = trace.len().checked_sub(1) else { return vec![] };
    // The search settles towards the end, so spend more time on the beginning.
    let at = t.clamp(0.0, 1.0).powf(0.8) * last as f32;
    let (from, k) = ((at as usize).min(last), at.fract());
    let k = k * k * (3.0 - 2.0 * k);
    let list = |r: &Rect| [r.x0 as f32, r.y0 as f32, r.x1 as f32, r.y1 as f32];
    let (a, b) = (&trace[from], &trace[(from + 1).min(last)]);
    a.iter()
        .zip(b)
        .map(|(a, b)| {
            let (a, b) = (list(a), list(b));
            [0, 1, 2, 3].map(|i| a[i] + (b[i] - a[i]) * k)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn goes_through_every_phase() {
        let r = Reveal::new(10.0, false);
        assert_eq!(r.phase(10.0), Phase::Search(0.0));
        assert!(matches!(r.phase(11.0), Phase::Search(t) if t > 0.5 && t < 0.6));
        assert!(matches!(r.phase(10.0 + SEARCH + 0.1), Phase::Rise(h) if h > 0.1 && h < 1.0));
        assert_eq!(r.phase(20.0), Phase::Done);
        assert!(matches!(Reveal::new(10.0, true).phase(10.0), Phase::Rise(_)));
    }

    #[test]
    fn starts_and_ends_on_real_moments() {
        let r = |x1| vec![Rect { x0: 0, y0: 0, x1, y1: 100 }];
        let trace = [r(100), r(300), r(200)];
        assert_eq!(rooms_at(&trace, 0.0), [[0.0, 0.0, 100.0, 100.0]]);
        assert_eq!(rooms_at(&trace, 1.0), [[0.0, 0.0, 200.0, 100.0]]);
        assert!(rooms_at(&[], 0.5).is_empty());
    }
}
