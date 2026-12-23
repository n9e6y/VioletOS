//! The Koch method: hear characters at full speed from the first day, starting with two and
//! adding one more each time nine answers in ten are right.
use std::collections::VecDeque;

/// The usual Koch order.
pub const ORDER: &str = "KMRSUAPTLOWI.NJEF0Y,VG5/Q9ZH38B?427C1D6X";
pub const FEWEST: usize = 2;
/// The last answers that decide on the next character: how many, how many right, and how many
/// times the newest must have come up.
const WINDOW: usize = 20;
const NEEDED: usize = 18;
const NEWEST: u32 = 5;

#[derive(Clone, Debug, PartialEq)]
pub struct Progress {
    /// How many characters of `ORDER` are in play.
    pub level: usize,
    /// (asked, right) for each character of `ORDER`.
    pub score: [(u32, u32); ORDER.len()],
    recent: VecDeque<bool>,
    /// How often the newest has been asked since it came in.
    newest: u32,
}

impl Default for Progress {
    fn default() -> Self {
        Self { level: FEWEST, score: [(0, 0); ORDER.len()], recent: VecDeque::new(), newest: 0 }
    }
}

impl Progress {
    pub fn characters(&self) -> &'static str {
        &ORDER[..self.level]
    }

    pub fn set_level(&mut self, level: usize) {
        let level = level.clamp(FEWEST, ORDER.len());
        if level != self.level {
            self.level = level;
            self.recent.clear();
            self.newest = 0;
        }
    }

    /// Per cent right for a character; none before it has been asked.
    pub fn accuracy(&self, c: char) -> Option<u32> {
        percent(self.score[ORDER.find(c)?])
    }

    pub fn overall(&self) -> Option<u32> {
        percent(self.score.iter().fold((0, 0), |a, s| (a.0 + s.0, a.1 + s.1)))
    }

    /// Record an answer. Returns the character it brought in, if it did.
    pub fn answer(&mut self, asked: char, given: char) -> Option<char> {
        let i = ORDER.find(asked)?;
        let right = asked == given;
        self.score[i].0 += 1;
        self.score[i].1 += u32::from(right);
        self.newest += u32::from(i + 1 == self.level);
        self.recent.push_back(right);
        if self.recent.len() > WINDOW {
            self.recent.pop_front();
        }
        let ready = self.recent.len() == WINDOW && self.recent.iter().filter(|r| **r).count() >= NEEDED && self.newest >= NEWEST;
        if !ready || self.level == ORDER.len() {
            return None;
        }
        self.set_level(self.level + 1);
        self.characters().chars().last()
    }

    /// The next character to ask; `roll` is any random number. Weak and little-heard ones come more often.
    pub fn pick(&self, roll: u64) -> char {
        let weight = |&(asked, right): &(u32, u32)| 1 + 4 * u64::from(asked - right + 1) / u64::from(asked + 1);
        let pool = &self.score[..self.level];
        let mut at = roll % pool.iter().map(weight).sum::<u64>();
        for (s, c) in pool.iter().zip(ORDER.chars()) {
            if at < weight(s) {
                return c;
            }
            at -= weight(s);
        }
        unreachable!("the roll is less than the sum of the weights")
    }

    pub fn write(&self) -> String {
        let recent: String = self.recent.iter().map(|r| if *r { '1' } else { '0' }).collect();
        let mut out = format!("koch 1\nlevel {}\nnewest {}\nrecent {recent}\n", self.level, self.newest);
        for (c, (asked, right)) in ORDER.chars().zip(self.score).filter(|(_, s)| s.0 > 0) {
            out += &format!("{c} {asked} {right}\n");
        }
        out + "end\n"
    }

    /// None for anything that is not a whole file of this kind.
    pub fn read(text: &str) -> Option<Self> {
        let body = text.strip_prefix("koch 1\n")?.strip_suffix("end\n")?;
        let mut p = Self::default();
        for line in body.lines() {
            let (key, value) = line.split_once(' ')?;
            match key {
                "level" => p.level = value.parse().ok().filter(|l| (FEWEST..=ORDER.len()).contains(l))?,
                "newest" => p.newest = value.parse().ok()?,
                "recent" => p.recent = value.chars().map(|c| c == '1').take(WINDOW).collect(),
                _ => {
                    let i = ORDER.find(key).filter(|_| key.len() == 1)?;
                    let (asked, right) = value.split_once(' ')?;
                    let score: (u32, u32) = (asked.parse().ok()?, right.parse().ok()?);
                    if score.1 > score.0 {
                        return None;
                    }
                    p.score[i] = score;
                }
            }
        }
        Some(p)
    }
}

fn percent((asked, right): (u32, u32)) -> Option<u32> {
    (asked > 0).then(|| ((u64::from(right) * 200 + u64::from(asked)) / (2 * u64::from(asked))) as u32)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_order_holds_forty_characters_once_each_and_all_have_a_code() {
        assert_eq!(ORDER.len(), 40);
        for (i, c) in ORDER.chars().enumerate() {
            assert_eq!(ORDER.find(c), Some(i));
            assert!(crate::code::encode(c).is_some());
        }
    }

    #[test]
    fn accuracy_is_kept_for_each_character() {
        let mut p = Progress::default();
        for given in ['K', 'M', 'K'] {
            p.answer('K', given);
        }
        assert_eq!((p.accuracy('K'), p.accuracy('M'), p.overall()), (Some(67), None, Some(67)));
    }

    #[test]
    fn nine_in_ten_bring_in_the_next_character() {
        let mut p = Progress::default();
        let mut came = Vec::new();
        for i in 0..20 {
            let asked = if i % 2 == 0 { 'K' } else { 'M' };
            came.extend(p.answer(asked, if i < 2 { '?' } else { asked }));
        }
        assert_eq!((came, p.level), (vec!['R'], 3));
        // the count starts again: the next needs twenty more, some of them the new one
        for _ in 0..40 {
            assert_eq!(p.answer('K', 'K'), None);
        }
        // three wrong in twenty are too many
        let mut p = Progress::default();
        for i in 0..20 {
            assert_eq!(p.answer('M', if i < 3 { 'K' } else { 'M' }), None);
        }
        assert_eq!(p.level, 2);
    }

    #[test]
    fn the_last_character_is_the_last() {
        let mut p = Progress::default();
        p.set_level(99);
        for _ in 0..40 {
            assert_eq!(p.answer('X', 'X'), None);
        }
        assert_eq!(p.level, 40);
    }

    #[test]
    fn only_characters_in_play_are_asked_and_weak_ones_more_often() {
        let mut p = Progress::default();
        p.set_level(3);
        for _ in 0..30 {
            p.answer('K', 'K');
            p.answer('M', 'M');
            p.answer('R', 'K');
        }
        p.set_level(3);
        let picks: String = (0..700).map(|r| p.pick(r)).collect();
        assert!(picks.chars().all(|c| p.characters().contains(c)));
        let count = |c| picks.matches(c).count();
        assert!(count('R') > 3 * count('K') && count('K') > 0, "{} {}", count('R'), count('K'));
    }

    #[test]
    fn progress_survives_being_written_and_damage_is_noticed() {
        let mut p = Progress::default();
        p.set_level(18);
        for c in p.characters().chars() {
            p.answer(c, 'K');
        }
        let text = p.write();
        assert_eq!(Progress::read(&text), Some(p));
        for cut in 0..text.len() {
            assert_eq!(Progress::read(&text[..cut]), None, "cut at {cut}");
        }
        assert_eq!(Progress::read("koch 1\nlevel 99\nend\n"), None);
        assert_eq!(Progress::read("koch 1\nK 1 2\nend\n"), None);
    }
}
