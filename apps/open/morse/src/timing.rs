//! Reading a hand on the key: how long a mark or a gap is decides what it was.
use crate::code;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mark {
    Dit,
    Dah,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Gap {
    /// Between two marks of one letter (1 unit).
    Mark,
    /// Between letters (3 units).
    Letter,
    /// Between words (7 units).
    Word,
}

pub const WPM: std::ops::RangeInclusive<u32> = 5..=30;

/// One dit at `wpm`, by the PARIS standard.
pub fn unit_ms(wpm: u32) -> f64 {
    1200.0 / wpm as f64
}

/// A mark this many units long or longer is a dah (halfway between 1 and 3).
const DAH: f64 = 2.0;
/// Gaps: halfway between 1 and 3, and between 3 and 7.
const LETTER: f64 = 2.0;
const WORD: f64 = 5.0;
/// Shorter than any mark a hand makes: the finger brushed the glass.
const BOUNCE_MS: f64 = 8.0;
/// How much each mark moves the unit towards the hand's own speed, and how far it may go.
const FOLLOW: f64 = 0.2;
const DRIFT: (f64, f64) = (0.6, 1.6);

/// The thresholds. They start at the chosen speed and follow the hand from there.
#[derive(Clone, Debug)]
pub struct Timing {
    set: f64,
    unit: f64,
}

impl Timing {
    pub fn new(wpm: u32) -> Self {
        let unit = unit_ms(wpm);
        Self { set: unit, unit }
    }

    pub fn mark(&self, ms: f64) -> Option<Mark> {
        if ms < BOUNCE_MS {
            None
        } else if ms < DAH * self.unit {
            Some(Mark::Dit)
        } else {
            Some(Mark::Dah)
        }
    }

    pub fn gap(&self, ms: f64) -> Gap {
        if ms < LETTER * self.unit {
            Gap::Mark
        } else if ms < WORD * self.unit {
            Gap::Letter
        } else {
            Gap::Word
        }
    }

    fn follow(&mut self, mark: Mark, ms: f64) {
        let one = if mark == Mark::Dah { ms / 3.0 } else { ms };
        self.unit = (self.unit + (one - self.unit) * FOLLOW).clamp(self.set * DRIFT.0, self.set * DRIFT.1);
    }
}

/// The longest text kept on the screen; older text goes first.
const KEEP: usize = 400;

/// Marks in, text out. Times are milliseconds on any one clock.
#[derive(Clone, Debug)]
pub struct Decoder {
    timing: Timing,
    down: Option<f64>,
    last_up: Option<f64>,
    /// The letter being keyed, as `.` and `-`.
    pub pattern: String,
    pub text: String,
}

impl Decoder {
    pub fn new(wpm: u32) -> Self {
        Self { timing: Timing::new(wpm), down: None, last_up: None, pattern: String::new(), text: String::new() }
    }

    /// A new speed, or another hand: the thresholds start again from `wpm`.
    pub fn set_wpm(&mut self, wpm: u32) {
        self.timing = Timing::new(wpm);
    }

    pub fn clear(&mut self) {
        self.down = None;
        self.last_up = None;
        self.pattern.clear();
        self.text.clear();
    }

    /// The tone begins. What the gap before it ended is settled first, by the time of the
    /// touch, so a screen that was busy does not run two letters into one.
    pub fn down(&mut self, t: f64) {
        self.tick(t);
        self.down = Some(t);
    }

    /// A straight key comes up: the length says which mark it was.
    pub fn up(&mut self, t: f64) -> Option<Mark> {
        let ms = t - self.down.take()?;
        let mark = self.timing.mark(ms)?;
        self.timing.follow(mark, ms);
        self.push(mark, t);
        Some(mark)
    }

    /// The paddle's keyer has finished a mark: there is nothing to guess.
    pub fn sent(&mut self, mark: Mark, t: f64) {
        self.down = None;
        self.push(mark, t);
    }

    /// The key went away under the finger (another app came in front).
    pub fn release(&mut self) {
        self.down = None;
    }

    fn push(&mut self, mark: Mark, t: f64) {
        // no code is longer than the error signal; one mark more says "not a character"
        if self.pattern.len() <= code::ERROR.len() {
            self.pattern.push(if mark == Mark::Dah { '-' } else { '.' });
        }
        self.last_up = Some(t);
    }

    /// Settle what the silence up to `t` has ended. True when the text or pattern changed.
    pub fn tick(&mut self, t: f64) -> bool {
        let (None, Some(up)) = (self.down, self.last_up) else { return false };
        let gap = self.timing.gap(t - up);
        let mut changed = false;
        if gap != Gap::Mark && !self.pattern.is_empty() {
            self.finish_letter();
            changed = true;
        }
        if gap == Gap::Word {
            if !self.text.is_empty() && !self.text.ends_with(' ') {
                self.text.push(' ');
                changed = true;
            }
            self.last_up = None;
        }
        changed
    }

    /// When `tick` next has something to settle.
    pub fn next(&self) -> Option<f64> {
        let (None, Some(up)) = (self.down, self.last_up) else { return None };
        Some(up + self.timing.unit * if self.pattern.is_empty() { WORD } else { LETTER })
    }

    fn finish_letter(&mut self) {
        let pattern = std::mem::take(&mut self.pattern);
        if pattern == code::ERROR {
            let kept = self.text.trim_end().rfind(' ').map_or(0, |i| i + 1);
            self.text.truncate(kept);
            return;
        }
        self.text.push(code::decode(&pattern).unwrap_or(code::UNKNOWN));
        // (every character here is ASCII, so bytes are characters)
        if self.text.len() > KEEP {
            self.text.drain(..self.text.len() - KEEP);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Key `text` by hand: `unit` is the hand's own dit, `wobble` stretches marks and gaps in turn.
    fn key(d: &mut Decoder, text: &str, unit: f64, wobble: f64) {
        let mut end = 0.0;
        for (i, tone) in code::schedule(text).iter().enumerate() {
            let off = if i % 2 == 0 { wobble } else { -wobble };
            d.down(1000.0 + (tone.from as f64 + off) * unit);
            end = 1000.0 + (tone.to as f64 - off) * unit;
            d.up(end);
        }
        d.tick(end + 4.0 * unit);
    }

    #[test]
    fn marks_and_gaps_split_halfway_at_every_speed() {
        for wpm in WPM {
            let (t, u) = (Timing::new(wpm), unit_ms(wpm));
            assert_eq!(t.mark(u), Some(Mark::Dit));
            assert_eq!(t.mark(1.99 * u), Some(Mark::Dit));
            assert_eq!(t.mark(2.0 * u), Some(Mark::Dah));
            assert_eq!(t.mark(3.0 * u), Some(Mark::Dah));
            assert_eq!(t.gap(u), Gap::Mark);
            assert_eq!(t.gap(1.99 * u), Gap::Mark);
            assert_eq!(t.gap(2.0 * u), Gap::Letter);
            assert_eq!(t.gap(4.99 * u), Gap::Letter);
            assert_eq!(t.gap(5.0 * u), Gap::Word);
        }
        assert_eq!(Timing::new(30).mark(5.0), None, "a brush of the glass is no mark");
    }

    #[test]
    fn keyed_text_is_read_back_at_every_speed_with_an_unsteady_hand() {
        let text = "THE QUICK BROWN FOX, 0123456789 (SOS)?";
        for wpm in WPM {
            for wobble in [0.0, 0.2] {
                let mut d = Decoder::new(wpm);
                key(&mut d, text, unit_ms(wpm), wobble);
                assert_eq!(d.text, text, "{wpm} wpm, wobble {wobble}");
            }
        }
    }

    #[test]
    fn the_thresholds_follow_a_hand_faster_or_slower_than_the_setting() {
        for hand in [0.7, 1.4] {
            let mut d = Decoder::new(15);
            key(&mut d, "PARIS PARIS PARIS", unit_ms(15) * hand, 0.0);
            assert!(d.text.ends_with("PARIS PARIS"), "{hand}: {}", d.text);
        }
        // but one very long press does not carry them away
        let mut t = Timing::new(15);
        for _ in 0..50 {
            t.follow(Mark::Dah, 5000.0);
        }
        assert_eq!(t.unit, unit_ms(15) * DRIFT.1);
    }

    #[test]
    fn letters_and_words_end_in_silence_and_not_under_a_held_key() {
        let mut d = Decoder::new(20); // a unit of 60 ms
        d.down(0.0);
        d.up(60.0);
        assert_eq!((d.next(), d.tick(179.0)), (Some(180.0), false));
        assert!(d.tick(180.0));
        assert_eq!((d.text.as_str(), d.next()), ("E", Some(360.0)));
        assert!(d.tick(360.0));
        assert_eq!((d.text.as_str(), d.next()), ("E ", None));
        d.down(1000.0);
        assert!(!d.tick(9000.0));
        assert_eq!(d.next(), None);
    }

    #[test]
    fn a_paddles_long_dah_does_not_end_the_letter_before_it_is_finished() {
        let mut d = Decoder::new(20);
        d.down(0.0);
        d.sent(Mark::Dit, 60.0);
        d.down(120.0);
        assert!(!d.tick(290.0));
        d.sent(Mark::Dah, 300.0);
        d.tick(500.0);
        assert_eq!(d.text, "A");
    }

    #[test]
    fn eight_dits_take_back_a_word_and_nonsense_is_marked() {
        let mut d = Decoder::new(20);
        d.text = "HELLO WRLD ".into();
        d.pattern = code::ERROR.into();
        d.finish_letter();
        assert_eq!(d.text, "HELLO ");
        for _ in 0..30 {
            d.push(Mark::Dit, 0.0);
        }
        d.finish_letter();
        assert_eq!(d.text, "HELLO *");
        d.text = "E".repeat(KEEP);
        d.pattern = "-".into();
        d.finish_letter();
        assert_eq!((d.text.len(), d.text.ends_with("ET")), (KEEP, true));
    }
}
