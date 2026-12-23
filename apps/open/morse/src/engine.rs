//! The sound: one thread that renders the tone and writes it to `/dev/violet/audio`.
//!
//! Everything is timed by counting samples. A touch is placed on that clock by when it was made,
//! a fixed `DELAY` later, so a mark sounds exactly as long as it was held, whatever block it
//! fell in. The device's ring would hold a third of a second; the thread keeps only `LEAD` in it.
use std::{
    collections::VecDeque,
    fs::{File, OpenOptions},
    io::Write,
    sync::mpsc::{channel, Receiver, Sender},
    time::{Duration, Instant},
};

use crate::{
    code,
    keyer::{Edge, Iambic},
    timing::Mark,
    tone::{Oscillator, RATE},
};

/// Frames rendered at a time (5 ms).
const BLOCK: usize = 240;
/// Written ahead of what is heard, so a late wake-up is not a gap.
const LEAD: Duration = Duration::from_millis(20);
/// From a touch to its place in the sound (28 ms): the lead, a block, and a little for the touch to arrive.
const DELAY: u64 = RATE as u64 * 28 / 1000;
/// The device stays open this long after the last sound, so the next one starts at once.
const KEEP_OPEN: u64 = RATE as u64 * 15;

/// The gate opened or closed by a finger.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Touch {
    Straight(bool),
    Paddles(bool, bool),
}

pub enum Command {
    Touch(Touch, Instant),
    Speed(u32),
    Pitch(u32),
    /// Send a text. What it reports carries this number.
    Play(u32, String),
    /// Stop sending, and forget every touch.
    Quiet,
    /// The same, and give the device back: the app is no longer in front.
    Close,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Report {
    /// The keyer's marks, and when they are heard.
    Begins(Instant),
    Ends(Mark, Instant),
    /// The character of the text now sounding.
    At(u32, usize),
    Done(u32),
    /// The device did not open.
    NoSound,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Event {
    Begins,
    Ends(Mark),
    At(u32, usize),
    Done(u32),
}

struct Play {
    id: u32,
    from: u64,
    wpm: u32,
    tones: Vec<code::Tone>,
    next: usize,
    told: Option<usize>,
}

/// Unit `units` of a message at `wpm`, in samples. Counted from the start each time, so rounding never adds up.
fn sample(units: u64, wpm: u32) -> u64 {
    units * u64::from(RATE) * 6 / (5 * u64::from(wpm))
}

/// What is rendered, apart from any device or clock.
struct Core {
    now: u64,
    tone: Oscillator,
    keyer: Iambic,
    straight: bool,
    touches: VecDeque<(u64, Touch)>,
    play: Option<Play>,
    wpm: u32,
    /// The last sample that was not silence.
    heard: u64,
}

impl Core {
    fn new(wpm: u32, pitch: u32) -> Self {
        Self {
            now: 0,
            tone: Oscillator::new(pitch),
            keyer: Iambic::new(sample(1, wpm) as u32),
            straight: false,
            touches: VecDeque::new(),
            play: None,
            wpm,
            heard: 0,
        }
    }

    fn speed(&mut self, wpm: u32) {
        self.wpm = wpm;
        self.keyer.set_unit(sample(1, wpm) as u32);
    }

    /// Touches keep their order, even when one is dated before the last.
    fn touch(&mut self, at: u64, touch: Touch) {
        let at = at.max(self.now).max(self.touches.back().map_or(0, |t| t.0));
        self.touches.push_back((at, touch));
    }

    fn play(&mut self, id: u32, text: &str) {
        self.play = Some(Play { id, from: self.now, wpm: self.wpm, tones: code::schedule(text), next: 0, told: None });
    }

    fn quiet(&mut self) {
        self.touches.clear();
        self.straight = false;
        self.keyer.reset();
        self.play = None;
    }

    fn busy(&self) -> bool {
        self.straight || !self.touches.is_empty() || self.play.is_some() || !self.keyer.idle() || !self.tone.silent()
    }

    fn playing(&mut self, events: &mut Vec<(u64, Event)>) -> bool {
        let Some(p) = self.play.as_mut() else { return false };
        let at = self.now - p.from;
        while p.tones.get(p.next).is_some_and(|t| at >= sample(t.to, p.wpm)) {
            p.next += 1;
        }
        let Some(t) = p.tones.get(p.next) else {
            events.push((self.now, Event::Done(p.id)));
            self.play = None;
            return false;
        };
        let on = at >= sample(t.from, p.wpm);
        if on && p.told != Some(t.index) {
            p.told = Some(t.index);
            events.push((self.now, Event::At(p.id, t.index)));
        }
        on
    }

    fn next(&mut self, events: &mut Vec<(u64, Event)>) -> f32 {
        while self.touches.front().is_some_and(|t| t.0 <= self.now) {
            match self.touches.pop_front().unwrap().1 {
                Touch::Straight(down) => self.straight = down,
                Touch::Paddles(dit, dah) => self.keyer.paddles(dit, dah),
            }
        }
        match self.keyer.step() {
            Some(Edge::Begins) => events.push((self.now, Event::Begins)),
            Some(Edge::Ends(m)) => events.push((self.now, Event::Ends(m))),
            None => {}
        }
        let on = self.playing(events) | self.straight | self.keyer.sounding();
        let s = self.tone.next(on);
        if !self.tone.silent() {
            self.heard = self.now;
        }
        self.now += 1;
        s
    }
}

pub struct Engine(Sender<Command>);

impl Engine {
    /// Start the thread; `report` is called on it.
    pub fn start(wpm: u32, pitch: u32, report: impl Fn(Report) + Send + 'static) -> Self {
        let (tx, rx) = channel();
        std::thread::spawn(move || run(rx, Core::new(wpm, pitch), report));
        Self(tx)
    }

    pub fn send(&self, command: Command) {
        let _ = self.0.send(command);
    }
}

/// As it opens, the device takes what is rendered here: 48 kHz, stereo, s16le.
fn open() -> Option<File> {
    OpenOptions::new().write(true).open("/dev/violet/audio").ok()
}

fn samples(d: Duration) -> u64 {
    (d.as_nanos() * u128::from(RATE) / 1_000_000_000) as u64
}

fn run(rx: Receiver<Command>, mut core: Core, report: impl Fn(Report)) {
    let mut events = Vec::new();
    let mut bytes = Vec::with_capacity(BLOCK * 4);
    // asleep until there is something to sound
    'asleep: loop {
        let Ok(mut first) = rx.recv().map(Some) else { return };
        let mut device: Option<File> = None;
        let mut tried = false;
        // `core.now` was `mark.1` at `mark.0`
        let mut mark = (Instant::now(), core.now);
        loop {
            while let Some(command) = first.take().or_else(|| rx.try_recv().ok()) {
                match command {
                    Command::Touch(touch, when) => {
                        let at = mark.1 + samples(when.saturating_duration_since(mark.0)) + DELAY;
                        core.touch(at, touch);
                    }
                    Command::Speed(wpm) => core.speed(wpm),
                    Command::Pitch(hz) => core.tone.set_pitch(hz),
                    Command::Play(id, text) => core.play(id, &text),
                    Command::Quiet => core.quiet(),
                    Command::Close => {
                        core.quiet();
                        // (closing cuts the sound off; the lead still in the ring is played)
                        continue 'asleep;
                    }
                }
            }
            if !core.busy() && (device.is_none() || core.now - core.heard > KEEP_OPEN) {
                continue 'asleep;
            }
            if !tried {
                tried = true;
                device = open();
                if device.is_none() {
                    report(Report::NoSound);
                }
                // opening may have taken a while: the clock starts now
                mark = (Instant::now(), core.now);
                core.heard = core.now;
            }
            bytes.clear();
            for _ in 0..BLOCK {
                let s = ((core.next(&mut events) * 32767.0) as i16).to_le_bytes();
                bytes.extend_from_slice(&[s[0], s[1], s[0], s[1]]);
            }
            if device.as_mut().is_some_and(|d| d.write_all(&bytes).is_err()) {
                device = None;
                report(Report::NoSound);
            }
            let instant = |s: u64| mark.0 + Duration::from_secs_f64((s - mark.1) as f64 / f64::from(RATE));
            for (at, event) in events.drain(..) {
                report(match event {
                    Event::Begins => Report::Begins(instant(at)),
                    Event::Ends(m) => Report::Ends(m, instant(at)),
                    Event::At(id, i) => Report::At(id, i),
                    Event::Done(id) => Report::Done(id),
                });
            }
            let (written, now) = (instant(core.now), Instant::now());
            if now > written {
                // held up for longer than the lead: go on from here, do not hurry after it
                mark = (now, core.now);
            } else {
                std::thread::sleep((written - now).saturating_sub(LEAD));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::timing::WPM;

    fn render(core: &mut Core, samples: u64) -> (Vec<f32>, Vec<(u64, Event)>) {
        let mut events = Vec::new();
        let sound = (0..samples).map(|_| core.next(&mut events)).collect();
        (sound, events)
    }

    #[test]
    fn a_message_ends_where_its_units_say_at_every_speed() {
        for wpm in WPM {
            let mut core = Core::new(wpm, 600);
            core.play(7, "PARIS PARIS");
            let (_, events) = render(&mut core, sample(100, wpm));
            // 50 units a word with its gap, so 93: no rounding has gathered on the way
            let exact = 93.0 * 1.2 / f64::from(wpm) * f64::from(RATE);
            let (at, last) = *events.last().unwrap();
            assert_eq!(last, Event::Done(7));
            assert!((at as f64 - exact).abs() <= 1.0, "{wpm} wpm: {at} for {exact}");
            let said: Vec<usize> = events.iter().filter_map(|(_, e)| if let Event::At(7, i) = e { Some(*i) } else { None }).collect();
            assert_eq!(said, [0, 1, 2, 3, 4, 6, 7, 8, 9, 10]);
            assert!(!core.busy());
        }
    }

    #[test]
    fn a_touch_sounds_exactly_as_long_as_it_was_held() {
        let mut core = Core::new(15, 600);
        core.touch(1000, Touch::Straight(true));
        core.touch(3400, Touch::Straight(false));
        let (sound, _) = render(&mut core, 6000);
        let first = sound.iter().position(|s| *s != 0.0).unwrap();
        let last = sound.iter().rposition(|s| *s != 0.0).unwrap();
        // (the wave itself starts from zero, one sample in)
        assert!((1000..1003).contains(&first), "{first}");
        assert!((last as i64 - (3400 + i64::from(crate::tone::RAMP))).abs() <= 3, "{last}");
    }

    #[test]
    fn touches_keep_their_order_and_none_is_lost_in_the_past() {
        let mut core = Core::new(15, 600);
        render(&mut core, 500);
        core.touch(100, Touch::Straight(true));
        core.touch(50, Touch::Straight(false));
        assert_eq!(core.touches, [(500, Touch::Straight(true)), (500, Touch::Straight(false))]);
        render(&mut core, 2000);
        assert!(!core.busy());
    }

    #[test]
    fn the_paddles_marks_are_reported_with_their_times() {
        let mut core = Core::new(20, 600); // a unit of 2880 samples
        core.touch(0, Touch::Paddles(false, true));
        core.touch(100, Touch::Paddles(false, false));
        assert_eq!(render(&mut core, 20_000).1, [(0, Event::Begins), (8640, Event::Ends(Mark::Dah))]);
    }

    #[test]
    fn quiet_lets_go_of_everything_without_a_click() {
        let mut core = Core::new(15, 600);
        core.play(1, "PARIS");
        core.touch(0, Touch::Straight(true));
        core.touch(0, Touch::Paddles(true, true));
        render(&mut core, 1000);
        core.quiet();
        let (sound, events) = render(&mut core, 1000);
        assert!(sound[0] != 0.0 || sound[1] != 0.0, "it falls along its ramp");
        assert!(sound[300..].iter().all(|s| *s == 0.0));
        assert!(events.is_empty() && !core.busy());
    }
}
