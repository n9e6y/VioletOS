//! An iambic keyer (mode B), stepped once per audio sample, so its marks are exact to the sample.
//! A held paddle repeats its mark; both held alternate; a paddle touched during the other's mark
//! is remembered, so letting go of a squeeze sends one more mark.
use crate::timing::Mark;

#[derive(Clone, Copy, PartialEq)]
enum Phase {
    Idle,
    Mark,
    Gap,
}

pub struct Iambic {
    /// Samples in one unit.
    unit: u32,
    held: [bool; 2],
    remembered: [bool; 2],
    phase: Phase,
    left: u32,
    last: Mark,
}

/// A mark's edges, as they happen.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Edge {
    Begins,
    Ends(Mark),
}

fn slot(mark: Mark) -> usize {
    mark as usize
}

fn other(mark: Mark) -> Mark {
    if mark == Mark::Dit { Mark::Dah } else { Mark::Dit }
}

impl Iambic {
    pub fn new(unit: u32) -> Self {
        Self { unit, held: [false; 2], remembered: [false; 2], phase: Phase::Idle, left: 0, last: Mark::Dah }
    }

    /// Takes effect from the next mark or gap.
    pub fn set_unit(&mut self, unit: u32) {
        self.unit = unit;
    }

    pub fn paddles(&mut self, dit: bool, dah: bool) {
        for (i, now) in [dit, dah].into_iter().enumerate() {
            // a new touch counts even if it is over before the keyer is free, except of the
            // paddle whose mark is sounding: that one is this mark
            let own = self.phase == Phase::Mark && i == slot(self.last);
            self.remembered[i] |= now && !self.held[i] && !own;
            self.held[i] = now;
        }
    }

    /// Let go of everything and forget it.
    pub fn reset(&mut self) {
        *self = Self::new(self.unit);
    }

    pub fn sounding(&self) -> bool {
        self.phase == Phase::Mark
    }

    pub fn idle(&self) -> bool {
        self.phase == Phase::Idle && self.held == [false; 2] && self.remembered == [false; 2]
    }

    fn begin(&mut self, mark: Mark) -> Option<Edge> {
        self.remembered[slot(mark)] = false;
        self.last = mark;
        self.phase = Phase::Mark;
        self.left = self.unit * if mark == Mark::Dah { 3 } else { 1 };
        Some(Edge::Begins)
    }

    /// What is asked for next, the other paddle first: that is what alternates a squeeze.
    fn choose(&mut self) -> Option<Edge> {
        for mark in [other(self.last), self.last] {
            if self.held[slot(mark)] || self.remembered[slot(mark)] {
                return self.begin(mark);
            }
        }
        self.phase = Phase::Idle;
        // from rest a squeeze begins with a dit
        self.last = Mark::Dah;
        None
    }

    /// One sample.
    pub fn step(&mut self) -> Option<Edge> {
        if self.phase == Phase::Idle {
            return self.choose();
        }
        let opposite = slot(other(self.last));
        self.remembered[opposite] |= self.held[opposite];
        self.left -= 1;
        if self.left > 0 {
            return None;
        }
        if self.phase == Phase::Mark {
            self.phase = Phase::Gap;
            self.left = self.unit;
            return Some(Edge::Ends(self.last));
        }
        self.choose()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const UNIT: u32 = 100;

    /// Run for `units`, with the paddles changing at the given units, and write down the marks.
    fn run(changes: &[(f32, bool, bool)], units: u32) -> String {
        let mut k = Iambic::new(UNIT);
        let mut out = String::new();
        for s in 0..units * UNIT {
            for &(at, dit, dah) in changes {
                if (at * UNIT as f32) as u32 == s {
                    k.paddles(dit, dah);
                }
            }
            if let Some(Edge::Ends(m)) = k.step() {
                out.push(if m == Mark::Dah { '-' } else { '.' });
            }
        }
        out
    }

    #[test]
    fn a_held_paddle_repeats() {
        assert_eq!(run(&[(0.0, true, false), (5.0, false, false)], 20), "...");
        assert_eq!(run(&[(0.0, false, true), (5.0, false, false)], 20), "--");
    }

    #[test]
    fn a_squeeze_alternates_and_sends_one_more_when_let_go() {
        // let go inside the dah: mode B adds the dit
        assert_eq!(run(&[(0.0, true, true), (3.0, false, false)], 30), ".-.");
        // C: dah first, then squeezed, let go inside the second dah
        assert_eq!(run(&[(0.0, false, true), (0.5, true, true), (7.5, false, false)], 30), "-.-.");
    }

    #[test]
    fn a_quick_touch_of_the_other_paddle_is_remembered() {
        // N: the dit is tapped and gone while the dah still sounds
        assert_eq!(run(&[(0.0, false, true), (1.0, false, false), (1.5, true, false), (1.8, false, false)], 20), "-.");
        // a tap far shorter than a mark still makes a whole one
        assert_eq!(run(&[(0.0, true, false), (0.05, false, false)], 10), ".");
    }

    #[test]
    fn marks_and_gaps_are_exact_to_the_sample() {
        let mut k = Iambic::new(UNIT);
        k.paddles(true, true);
        let edges: Vec<(u32, Edge)> = (0..1000).filter_map(|s| k.step().map(|e| (s, e))).take(5).collect();
        assert_eq!(edges, [
            (0, Edge::Begins), (100, Edge::Ends(Mark::Dit)),
            (200, Edge::Begins), (500, Edge::Ends(Mark::Dah)),
            (600, Edge::Begins),
        ]);
    }
}
