//! The three pages and what a finger does on them.
use std::collections::BTreeMap;
use std::ops::Range;
use std::time::{Duration, Instant};

use violet::{
    device::{self, Event},
    faceplate::{
        self as fp,
        parts::{self, Tone},
        tokens::{device::HANDSET, layout, size, space},
        Style, Typography,
    },
    keyboard::{self, Key, Keyboard},
    Canvas, Color, Fonts, Rect,
};

use crate::{
    code,
    engine::{Command, Engine, Report, Touch},
    koch::{Progress, ORDER},
    store::{Settings, Store, MESSAGE},
    timing::{unit_ms, Decoder, WPM},
    tone::PITCH,
};

type Frame = (f32, f32, f32, f32);

const X: f32 = layout::MARGIN;
const W: f32 = HANDSET.width - 2.0 * layout::MARGIN;
const GAP: f32 = space::S8;
const TABS: Frame = (X, 98.0, W, size::CONTROL_MD);
const STEP_Y: f32 = TABS.1 + TABS.3 + GAP;
const STEP_W: f32 = (W - GAP) / 2.0;
/// The − and + at the ends of a stepper.
const STEP_KEY: f32 = 48.0;
/// Where a page's own content begins, and where it ends: below is the way home.
const TOP: f32 = STEP_Y + size::CONTROL_MD + GAP;
const FOOT: f32 = 744.0;
const PAD: Frame = (X, 524.0, W, FOOT - 524.0);
const PAPER: Frame = (X, TOP + size::CONTROL_MD + GAP, W, PAD.1 - GAP - (TOP + size::CONTROL_MD + GAP));
const TRAY: f32 = keyboard::TOP as f32 / fp::SCALE;
const SEND_KEY: f32 = 56.0;
const CLEAR: (f32, f32) = (72.0, 40.0);

const TAB_NAMES: [&str; 3] = ["Key", "Send", "Learn"];
/// The first finger, as an app that asks for only one is told of it. The others have the glass's own numbers.
const FIRST: u16 = u16::MAX;

/// A step held down goes on by itself.
const REPEAT_AFTER: Duration = Duration::from_millis(400);
const REPEAT_EVERY: Duration = Duration::from_millis(90);

#[derive(Clone, Copy, Debug, PartialEq)]
enum Hit {
    Tab(usize),
    Speed(i32),
    Pitch(i32),
    Level(i32),
    Mode(bool),
    Pad,
    Clear,
    Play,
    Erase,
    Ask,
    Answer(char),
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Lesson {
    Idle,
    Asked(char),
    Shown { asked: char, given: char, came: Option<char>, until: Instant },
}

pub struct App {
    set: Settings,
    saved: Settings,
    store: Store,
    engine: Engine,
    decoder: Decoder,
    koch: Progress,
    lesson: Lesson,
    type_: Typography,
    keyboard: Keyboard,
    fonts: Fonts,
    /// The control under the first finger, and whether the finger is still on it.
    held: Option<(Hit, bool)>,
    repeat: Option<Instant>,
    typing: bool,
    straight: bool,
    /// Fingers that came down on the paddles, and the side each is on now (true: dah).
    fingers: BTreeMap<u16, Option<bool>>,
    paddles: (bool, bool),
    /// The number of the text that is sounding, and the character it has reached.
    playing: Option<u32>,
    at: Option<usize>,
    plays: u32,
    no_sound: bool,
    dirty: Rect,
    origin: Instant,
    random: u64,
}

fn rect((x, y, w, h): Frame) -> Rect {
    fp::bounds(x, y, w, h)
}

fn inside((x, y, w, h): Frame, px: f32, py: f32, slop: f32) -> bool {
    px >= x - slop && px < x + w + slop && py >= y - slop && py < y + h + slop
}

fn everything() -> Rect {
    fp::bounds(0.0, 0.0, HANDSET.width, HANDSET.height)
}

/// The keys of the drill for `n` characters: columns, and the height of a key.
fn grid(n: usize) -> (usize, f32) {
    let cols = match n {
        0..=4 => 2,
        5..=9 => 3,
        10..=16 => 4,
        17..=25 => 5,
        _ => 6,
    };
    let rows = n.div_ceil(cols) as f32;
    (cols, ((346.0 - (rows - 1.0) * layout::SEAM) / rows).min(88.0))
}

fn grid_top(n: usize) -> f32 {
    let (cols, h) = grid(n);
    let rows = n.div_ceil(cols) as f32;
    FOOT - rows * h - (rows - 1.0) * layout::SEAM
}

fn answer_frame(i: usize, n: usize) -> Frame {
    let (cols, h) = grid(n);
    let w = (W - (cols - 1) as f32 * layout::SEAM) / cols as f32;
    (X + (i % cols) as f32 * (w + layout::SEAM), grid_top(n) + (i / cols) as f32 * (h + layout::SEAM), w, h)
}

fn card_frame(n: usize) -> Frame {
    (X, TOP, W, grid_top(n) - GAP - TOP)
}

fn ask_frame(n: usize) -> Frame {
    let c = card_frame(n);
    (c.0 + layout::PAD, c.1 + c.3 - layout::PAD - size::CONTROL_MD, c.2 - 2.0 * layout::PAD, size::CONTROL_MD)
}

fn clear_frame() -> Frame {
    (PAPER.0 + PAPER.2 - layout::PAD - CLEAR.0, PAPER.1 + PAPER.3 - layout::PAD - CLEAR.1, CLEAR.0, CLEAR.1)
}

fn note_frame() -> Frame {
    (X, TOP, W, TRAY - 2.0 * GAP - SEND_KEY - TOP)
}

fn play_frame() -> Frame {
    (X, TRAY - GAP - SEND_KEY, W - 96.0 - GAP, SEND_KEY)
}

fn erase_frame() -> Frame {
    (X + W - 96.0, TRAY - GAP - SEND_KEY, 96.0, SEND_KEY)
}

fn paddle_frame(dah: bool) -> Frame {
    let w = (PAD.2 - layout::SEAM) / 2.0;
    (if dah { PAD.0 + w + layout::SEAM } else { PAD.0 }, PAD.1, w, PAD.3)
}

/// A pattern as dots and bars; returns its width.
fn marks_width(pattern: &str, u: f32) -> f32 {
    pattern.chars().map(|m| if m == '-' { 4.0 * u } else { 2.0 * u }).sum::<f32>() - if pattern.is_empty() { 0.0 } else { u }
}

fn marks(cv: &mut Canvas, pattern: &str, mut x: f32, y: f32, u: f32, ink: Color) {
    for m in pattern.chars() {
        let w = if m == '-' { 3.0 * u } else { u };
        cv.round_rect_alpha(fp::bounds(x, y, w, u), u / 2.0 * fp::SCALE, ink, (ink >> 24) as f32 / 255.0);
        x += w + u;
    }
}

/// `text` in lines no wider than `room`, as ranges of bytes: broken at spaces, and inside a word only if it must be.
fn wrap(f: &Typography, style: Style, text: &str, room: f32) -> Vec<Range<usize>> {
    let mut lines = Vec::new();
    let mut start = 0;
    let mut space = None;
    for (i, c) in text.char_indices() {
        let end = i + c.len_utf8();
        // a space may hang over the edge
        if c == ' ' {
            space = Some(end);
            continue;
        }
        if f.width(style, &text[start..end]) > room && i > start {
            let cut = space.filter(|s| *s > start).unwrap_or(i);
            lines.push(start..cut);
            start = cut;
            space = None;
        }
    }
    lines.push(start..text.len());
    lines
}

impl App {
    pub fn new(store: Store, report: impl Fn(Report) + Send + 'static) -> Self {
        let set = store.settings();
        Self {
            engine: Engine::start(set.wpm, set.pitch, report),
            decoder: Decoder::new(set.wpm),
            koch: store.progress(),
            lesson: Lesson::Idle,
            type_: Typography::load(),
            keyboard: Keyboard::with_action("send").without_emoji(),
            fonts: Fonts::load(),
            held: None,
            repeat: None,
            typing: false,
            straight: false,
            fingers: BTreeMap::new(),
            paddles: (false, false),
            playing: None,
            at: None,
            plays: 0,
            no_sound: false,
            dirty: everything(),
            origin: Instant::now(),
            random: std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(1, |d| d.as_nanos() as u64) | 1,
            saved: set.clone(),
            set,
            store,
        }
    }

    pub fn take_dirty(&mut self) -> Rect {
        std::mem::replace(&mut self.dirty, Rect::new(0, 0, 0, 0))
    }

    fn redraw(&mut self, area: Rect) {
        self.dirty = if self.dirty.is_empty() { area } else { self.dirty.union(area) };
    }

    fn ms(&self, t: Instant) -> f64 {
        t.saturating_duration_since(self.origin).as_secs_f64() * 1000.0
    }

    // ------------------------------------------------------------ what is where

    /// Every control of the page in view.
    fn controls(&self) -> Vec<(Hit, Frame)> {
        let tab_w = (W - 2.0 * space::S4) / 3.0;
        let mut all: Vec<(Hit, Frame)> = (0..3).map(|i| (Hit::Tab(i), (X + space::S4 + i as f32 * tab_w, TABS.1, tab_w, TABS.3))).collect();
        let mut stepper = |x: f32, less: Hit, more: Hit| {
            all.push((less, (x, STEP_Y, STEP_KEY, size::CONTROL_MD)));
            all.push((more, (x + STEP_W - STEP_KEY, STEP_Y, STEP_KEY, size::CONTROL_MD)));
        };
        stepper(X, Hit::Speed(-1), Hit::Speed(1));
        let right = X + STEP_W + GAP;
        if self.set.tab == 2 {
            stepper(right, Hit::Level(-1), Hit::Level(1));
        } else {
            stepper(right, Hit::Pitch(-20), Hit::Pitch(20));
        }
        match self.set.tab {
            0 => {
                let half = W / 2.0;
                all.push((Hit::Mode(false), (X, TOP, half, size::CONTROL_MD)));
                all.push((Hit::Mode(true), (X + half, TOP, half, size::CONTROL_MD)));
                all.push((Hit::Clear, clear_frame()));
                all.push((Hit::Pad, PAD));
            }
            1 => {
                all.push((Hit::Play, play_frame()));
                all.push((Hit::Erase, erase_frame()));
            }
            _ => {
                let n = self.koch.level;
                all.push((Hit::Ask, ask_frame(n)));
                all.extend(self.koch.characters().chars().enumerate().map(|(i, c)| (Hit::Answer(c), answer_frame(i, n))));
            }
        }
        all
    }

    fn hit(&self, x: f32, y: f32) -> Option<(Hit, Frame)> {
        self.controls().into_iter().find(|(_, f)| inside(*f, x, y, 0.0))
    }

    fn down_on(&self, hit: Hit) -> bool {
        self.held == Some((hit, true))
    }

    // ------------------------------------------------------------ input

    pub fn input(&mut self, e: &Event) {
        let now = Instant::now();
        let (x, y) = (e.x as f32 / fp::SCALE, e.y as f32 / fp::SCALE);
        match e.kind {
            device::LIFECYCLE => {
                if e.focus_gained() {
                    fp::refresh();
                    self.no_sound = false;
                    self.redraw(everything());
                } else if e.value == device::FOCUS_LOST {
                    self.leave();
                }
            }
            device::TOUCH_DOWN => self.touch_down(x, y, e, now),
            device::TOUCH_MOVE => self.touch_move(x, y, e, now),
            device::TOUCH_UP => self.touch_up(e, now),
            device::MT_DOWN if self.on_paddles() && inside(PAD, x, y, 0.0) => self.finger(e.code, Some(Some(self.side(x))), made(e, now)),
            device::MT_MOVE if self.fingers.contains_key(&e.code) => {
                let side = inside(PAD, x, y, space::S24).then(|| self.side(x));
                self.finger(e.code, Some(side), made(e, now));
            }
            device::MT_UP => self.finger(e.code, None, made(e, now)),
            _ if self.set.tab == 1 => {
                if let Some(key) = keyboard::from_event(e) {
                    self.type_keys(vec![key]);
                }
            }
            _ => {}
        }
    }

    fn on_paddles(&self) -> bool {
        self.set.tab == 0 && self.set.paddles
    }

    fn side(&self, x: f32) -> bool {
        x >= PAD.0 + PAD.2 / 2.0
    }

    fn touch_down(&mut self, x: f32, y: f32, e: &Event, now: Instant) {
        if self.set.tab == 1 && y >= TRAY {
            self.typing = true;
            let keys = self.keyboard.touch(e.kind, e.x, e.y, &self.set.message);
            self.type_keys(keys);
            return;
        }
        let Some((hit, frame)) = self.hit(x, y) else { return };
        match hit {
            Hit::Pad if self.set.paddles => return self.finger(FIRST, Some(Some(self.side(x))), made(e, now)),
            Hit::Pad => {
                self.silence();
                self.straight = true;
                let when = made(e, now);
                self.engine.send(Command::Touch(Touch::Straight(true), when));
                self.decoder.down(self.ms(when));
                fp::feel::haptic("press");
                self.redraw(rect(PAD).union(rect(PAPER)));
                return;
            }
            Hit::Speed(_) | Hit::Pitch(_) | Hit::Level(_) => {
                self.step(hit);
                self.repeat = Some(now + REPEAT_AFTER);
            }
            // an answer counts as the finger comes down: the ear is quicker than a tap
            Hit::Answer(c) => self.answer(c, now),
            _ => fp::feel::key_down(Tone::Key, true),
        }
        self.held = Some((hit, true));
        self.redraw(rect(frame));
    }

    fn touch_move(&mut self, x: f32, y: f32, e: &Event, now: Instant) {
        if self.typing {
            let keys = self.keyboard.touch(e.kind, e.x, e.y, &self.set.message);
            return self.type_keys(keys);
        }
        if self.fingers.contains_key(&FIRST) {
            let side = inside(PAD, x, y, space::S24).then(|| self.side(x));
            return self.finger(FIRST, Some(side), made(e, now));
        }
        let Some((hit, on)) = self.held else { return };
        let frame = self.controls().into_iter().find(|(h, _)| *h == hit).map(|(_, f)| f);
        let still = frame.is_some_and(|f| inside(f, x, y, space::S12));
        if still != on {
            self.held = Some((hit, still));
            self.repeat = None;
            self.redraw(frame.map_or(everything(), rect));
        }
    }

    fn touch_up(&mut self, e: &Event, now: Instant) {
        if std::mem::take(&mut self.typing) {
            let keys = self.keyboard.touch(e.kind, e.x, e.y, &self.set.message);
            return self.type_keys(keys);
        }
        if self.fingers.contains_key(&FIRST) {
            self.finger(FIRST, None, made(e, now));
        }
        if std::mem::take(&mut self.straight) {
            let when = made(e, now);
            self.engine.send(Command::Touch(Touch::Straight(false), when));
            self.decoder.up(self.ms(when));
            self.redraw(rect(PAD).union(rect(PAPER)));
        }
        self.repeat = None;
        if let Some((hit, on)) = self.held.take() {
            if on {
                self.act(hit);
            }
            self.redraw(everything());
            self.save_settings();
        }
    }

    /// A finger on the paddles: `None` when it lifts, `Some(None)` when it has slid off them.
    fn finger(&mut self, id: u16, side: Option<Option<bool>>, when: Instant) {
        match side {
            Some(side) => self.fingers.insert(id, side),
            None => self.fingers.remove(&id),
        };
        let held = |dah: bool| self.fingers.values().any(|s| *s == Some(dah));
        let paddles = (held(false), held(true));
        if paddles == self.paddles {
            return;
        }
        if paddles.0 && !self.paddles.0 || paddles.1 && !self.paddles.1 {
            fp::feel::haptic("press");
        }
        self.paddles = paddles;
        self.engine.send(Command::Touch(Touch::Paddles(paddles.0, paddles.1), when));
        self.redraw(rect(PAD));
    }

    fn type_keys(&mut self, keys: Vec<Key>) {
        for key in keys {
            if key == Key::Go {
                self.play_message();
            } else if self.keyboard.press(key, &mut self.set.message, MESSAGE) && self.playing.is_some() {
                self.silence();
            }
        }
        // (the letter over the finger stands above the tray)
        self.redraw(fp::bounds(0.0, TOP, HANDSET.width, HANDSET.height - TOP));
    }

    fn step(&mut self, hit: Hit) {
        let within = |v: u32, by: i32, r: std::ops::RangeInclusive<u32>| v.saturating_add_signed(by).clamp(*r.start(), *r.end());
        let was = (self.set.wpm, self.set.pitch, self.koch.level);
        match hit {
            Hit::Speed(by) => {
                self.set.wpm = within(self.set.wpm, by, WPM);
                self.decoder.set_wpm(self.set.wpm);
                self.engine.send(Command::Speed(self.set.wpm));
            }
            Hit::Pitch(by) => {
                self.set.pitch = within(self.set.pitch, by, PITCH);
                self.engine.send(Command::Pitch(self.set.pitch));
            }
            Hit::Level(by) => {
                self.koch.set_level(self.koch.level.saturating_add_signed(by as isize));
                if self.koch.level != was.2 {
                    self.silence();
                    self.lesson = Lesson::Idle;
                    let _ = self.store.save_progress(&self.koch);
                }
            }
            _ => return,
        }
        if (self.set.wpm, self.set.pitch, self.koch.level) != was {
            fp::feel::haptic("tick");
            self.redraw(if matches!(hit, Hit::Level(_)) { everything() } else { fp::bounds(0.0, STEP_Y, HANDSET.width, size::CONTROL_MD) });
        }
    }

    fn act(&mut self, hit: Hit) {
        match hit {
            Hit::Tab(tab) if tab != self.set.tab => {
                self.let_go();
                self.set.tab = tab;
            }
            Hit::Mode(paddles) if paddles != self.set.paddles => {
                self.let_go();
                self.set.paddles = paddles;
                self.decoder.set_wpm(self.set.wpm);
            }
            Hit::Clear => self.decoder.clear(),
            Hit::Play if self.playing.is_some() => self.silence(),
            Hit::Play => self.play_message(),
            Hit::Erase => {
                self.silence();
                self.set.message.clear();
            }
            Hit::Ask => match self.lesson {
                Lesson::Asked(c) => self.play(&c.to_string()),
                _ => self.ask(),
            },
            _ => {}
        }
    }

    // ------------------------------------------------------------ sound

    fn play(&mut self, text: &str) {
        self.silence();
        self.plays += 1;
        self.playing = Some(self.plays);
        self.engine.send(Command::Play(self.plays, text.into()));
    }

    fn play_message(&mut self) {
        if code::schedule(&self.set.message).is_empty() {
            fp::feel::haptic("error");
            return;
        }
        let text = self.set.message.clone();
        self.play(&text);
        self.save_settings();
    }

    /// Stop what is being sent, if anything is.
    fn silence(&mut self) {
        if self.playing.take().is_some() {
            self.engine.send(Command::Quiet);
        }
        self.at = None;
    }

    /// Every finger is off and nothing sounds.
    fn let_go(&mut self) {
        self.engine.send(Command::Quiet);
        self.playing = None;
        self.at = None;
        self.held = None;
        self.repeat = None;
        self.typing = false;
        self.straight = false;
        self.fingers.clear();
        self.paddles = (false, false);
        self.decoder.release();
        self.lesson = Lesson::Idle;
    }

    /// Another application comes in front.
    pub fn leave(&mut self) {
        self.let_go();
        self.engine.send(Command::Close);
        self.save_settings();
        self.redraw(everything());
    }

    fn save_settings(&mut self) {
        if self.set != self.saved && self.store.save_settings(&self.set).is_ok() {
            self.saved = self.set.clone();
        }
    }

    pub fn sound(&mut self, report: Report) {
        match report {
            Report::Begins(at) if self.on_paddles() => self.decoder.down(self.ms(at)),
            Report::Ends(mark, at) if self.on_paddles() => self.decoder.sent(mark, self.ms(at)),
            Report::At(id, i) if self.playing == Some(id) => self.at = Some(i),
            Report::Done(id) if self.playing == Some(id) => {
                self.playing = None;
                self.at = None;
            }
            Report::NoSound => self.no_sound = true,
            _ => return,
        }
        let page = if self.set.tab == 0 { rect(PAPER) } else { fp::bounds(0.0, TOP, HANDSET.width, TRAY - TOP) };
        self.redraw(page);
    }

    // ------------------------------------------------------------ the drill

    fn ask(&mut self) {
        // xorshift64
        self.random ^= self.random << 13;
        self.random ^= self.random >> 7;
        self.random ^= self.random << 17;
        let c = self.koch.pick(self.random >> 8);
        self.lesson = Lesson::Asked(c);
        self.play(&c.to_string());
        self.redraw(everything());
    }

    fn answer(&mut self, given: char, now: Instant) {
        let Lesson::Asked(asked) = self.lesson else {
            // nothing is asked: hear the character
            if self.lesson == Lesson::Idle {
                self.play(&given.to_string());
            }
            return;
        };
        let came = self.koch.answer(asked, given);
        let _ = self.store.save_progress(&self.koch);
        let right = asked == given;
        fp::feel::haptic(if right { "success" } else { "error" });
        // a wrong answer is followed by the character again, a right one that brings in a new one by the new one
        let again = came.or((!right).then_some(asked));
        let mut wait = 700.0;
        if let Some(c) = again {
            self.play(&c.to_string());
            let units = code::schedule(&c.to_string()).last().map_or(0, |t| t.to);
            wait = 1200.0 + units as f64 * unit_ms(self.set.wpm);
        }
        self.lesson = Lesson::Shown { asked, given, came, until: now + Duration::from_secs_f64(wait / 1000.0) };
        self.redraw(everything());
    }

    // ------------------------------------------------------------ time

    pub fn next(&self) -> Option<Instant> {
        let decoder = self.decoder.next().filter(|_| self.set.tab == 0).map(|ms| self.origin + Duration::from_secs_f64(ms / 1000.0) + Duration::from_micros(100));
        let typing = self.keyboard.next_tick().filter(|_| self.set.tab == 1);
        let lesson = if let Lesson::Shown { until, .. } = self.lesson { Some(until) } else { None };
        [decoder, typing, lesson, self.repeat].into_iter().flatten().min()
    }

    pub fn tick(&mut self, now: Instant) {
        if self.set.tab == 0 && self.decoder.tick(self.ms(now)) {
            self.redraw(rect(PAPER));
        }
        if self.set.tab == 1 {
            let (keys, changed) = self.keyboard.tick();
            if changed || !keys.is_empty() {
                self.type_keys(keys);
            }
        }
        if let (Some(at), Some((hit, true))) = (self.repeat, self.held) {
            if at <= now {
                self.step(hit);
                self.repeat = Some(now + REPEAT_EVERY);
            }
        }
        if let Lesson::Shown { until, .. } = self.lesson {
            if until <= now {
                self.ask();
            }
        }
    }

    // ------------------------------------------------------------ drawing

    pub fn draw(&self, cv: &mut Canvas, area: Rect) {
        let f = &self.type_;
        cv.set_clip(area);
        cv.fill(area, fp::g().chassis);
        parts::title(cv, f, "Morse", false);
        parts::segmented(cv, f, TABS.0, TABS.1, TABS.2, &TAB_NAMES, self.set.tab as f32, self.set.tab, false);
        self.stepper(cv, X, &format!("{} wpm", self.set.wpm), Hit::Speed(-1), Hit::Speed(1));
        let right = X + STEP_W + GAP;
        if self.set.tab == 2 {
            self.stepper(cv, right, &format!("{} of {}", self.koch.level, ORDER.len()), Hit::Level(-1), Hit::Level(1));
        } else {
            self.stepper(cv, right, &format!("{} Hz", self.set.pitch), Hit::Pitch(-20), Hit::Pitch(20));
        }
        match self.set.tab {
            0 => self.draw_key(cv, area),
            1 => self.draw_send(cv),
            _ => self.draw_learn(cv),
        }
        fp::home_indicator(cv);
        cv.reset_clip();
    }

    fn stepper(&self, cv: &mut Canvas, x: f32, value: &str, less: Hit, more: Hit) {
        let (f, b, h) = (&self.type_, fp::b(), size::CONTROL_MD);
        fp::plate(cv, fp::bounds(x, STEP_Y, STEP_W, h), b.key);
        for (hit, sign, left) in [(less, "−", x), (more, "+", x + STEP_W - STEP_KEY)] {
            if self.down_on(hit) {
                fp::plate(cv, fp::bounds(left, STEP_Y, STEP_KEY, h), b.key_pressed);
            }
            f.label_mid(cv, fp::t().title, sign, left, left + STEP_KEY, STEP_Y + (h - fp::t().title.line) / 2.0, b.ink_1);
        }
        f.label_mid(cv, fp::t().label, value, x, x + STEP_W, STEP_Y + (h - fp::t().label.line) / 2.0, b.ink_1);
    }

    /// The end of a text in a card, or around character `at` of it; what is before `at` is printed darker.
    fn paper(&self, cv: &mut Canvas, (x, y, w, h): Frame, text: &str, at: Option<usize>, hint: &str) {
        let (f, b, style) = (&self.type_, fp::b(), fp::t().title);
        let (left, room) = (x + layout::PAD_LG, w - 2.0 * layout::PAD_LG);
        if text.is_empty() {
            for (i, line) in parts::wrap(f, fp::t().body, hint, room).iter().enumerate() {
                f.label(cv, fp::t().body, line, left, y + i as f32 * fp::t().body.line, b.ink_2);
            }
            return;
        }
        let lines = wrap(f, style, text, room);
        let fits = ((h / style.line) as usize).max(1);
        let reached = at.map(|at| text.char_indices().nth(at + 1).map_or(text.len(), |(i, _)| i));
        let last = reached.map_or(lines.len(), |r| lines.iter().position(|l| r <= l.end).map_or(lines.len(), |i| i + 1).max(fits.min(lines.len())));
        for (i, line) in lines[last.saturating_sub(fits)..last].iter().enumerate() {
            let top = y + i as f32 * style.line;
            let cut = reached.unwrap_or(text.len()).clamp(line.start, line.end);
            let (sent, rest) = (&text[line.start..cut], &text[cut..line.end]);
            f.label(cv, style, sent, left, top, b.ink_1);
            if !rest.is_empty() {
                f.label(cv, style, rest, left + f.width(style, &text[line.start..line.end]) - f.width(style, rest), top, b.ink_3);
            }
        }
    }

    fn draw_key(&self, cv: &mut Canvas, area: Rect) {
        let (f, b) = (&self.type_, fp::b());
        let mode = usize::from(self.set.paddles);
        parts::segmented(cv, f, X, TOP, W, &["Straight key", "Paddles"], mode as f32, mode, false);
        if area.touches(rect(PAPER)) {
            fp::tile(cv, rect(PAPER), b.key);
            let c = clear_frame();
            let text = (PAPER.0, PAPER.1 + layout::PAD_LG, PAPER.2, c.1 - GAP - PAPER.1 - layout::PAD_LG);
            let hint = if self.no_sound {
                "The speaker is not available. You can still key without sound."
            } else if self.set.paddles {
                "Hold the left side for dits, the right side for dahs, or both to alternate."
            } else {
                "Tap for a dit, hold three times as long for a dah. Your letters appear here."
            };
            self.paper(cv, text, &self.decoder.text, None, hint);
            marks(cv, &self.decoder.pattern, PAPER.0 + layout::PAD_LG, c.1 + (CLEAR.1 - 8.0) / 2.0, 8.0, b.ink_1);
            if !self.decoder.text.is_empty() {
                fp::plate(cv, rect(c), if self.down_on(Hit::Clear) { b.key_pressed } else { b.key_well });
                f.label_mid(cv, fp::t().label, "Clear", c.0, c.0 + c.2, c.1 + (c.3 - fp::t().label.line) / 2.0, b.ink_1);
            }
        }
        if !area.touches(rect(PAD)) {
            return;
        }
        let pad = |cv: &mut Canvas, frame: Frame, word: &str, pattern: &str, down: bool| {
            let t = if down { 2.0 } else { 0.0 };
            parts::key_plate(cv, fp::bounds(frame.0 + t, frame.1 + t, frame.2 - 2.0 * t, frame.3 - 2.0 * t), Tone::Strong, down);
            let ink = parts::key_tones(Tone::Strong, down).1;
            let (mid, u) = (frame.1 + frame.3 / 2.0, 12.0);
            marks(cv, pattern, frame.0 + (frame.2 - marks_width(pattern, u)) / 2.0, mid - u, u, ink);
            f.label_mid(cv, fp::t().label, word, frame.0, frame.0 + frame.2, mid + space::S12, ink);
        };
        if self.set.paddles {
            pad(cv, paddle_frame(false), "Dit", ".", self.paddles.0);
            pad(cv, paddle_frame(true), "Dah", "-", self.paddles.1);
        } else {
            pad(cv, PAD, "Key", ".-", self.straight);
        }
    }

    fn draw_send(&self, cv: &mut Canvas) {
        let f = &self.type_;
        let note = note_frame();
        fp::tile(cv, rect(note), fp::b().key);
        // Morse has no small letters
        let text = self.set.message.to_ascii_uppercase();
        let marks_at = note.1 + note.3 - layout::PAD_LG - 8.0;
        let place = (note.0, note.1 + layout::PAD_LG, note.2, marks_at - GAP - note.1 - layout::PAD_LG);
        self.paper(cv, place, &text, self.at, "Type a message, then play it.");
        if let Some(pattern) = self.at.and_then(|i| text.chars().nth(i)).and_then(code::encode) {
            marks(cv, pattern, note.0 + layout::PAD_LG, marks_at, 8.0, fp::b().ink_1);
        } else if self.no_sound {
            f.label(cv, fp::t().caption, "The speaker is not available", note.0 + layout::PAD_LG, marks_at - 6.0, fp::b().ink_2);
        }
        let (p, e) = (play_frame(), erase_frame());
        parts::key(cv, f, p.0, p.1, p.2, p.3, if self.playing.is_some() { "Stop" } else { "Play" }, None, Tone::Strong, self.down_on(Hit::Play));
        parts::key(cv, f, e.0, e.1, e.2, e.3, "Clear", None, Tone::Key, self.down_on(Hit::Erase));
        self.keyboard.draw(cv, &self.fonts);
    }

    fn draw_learn(&self, cv: &mut Canvas) {
        let (f, b, n) = (&self.type_, fp::b(), self.koch.level);
        let (card, ask) = (card_frame(n), ask_frame(n));
        fp::tile(cv, rect(card), b.key);
        let (sign, said, word) = match self.lesson {
            Lesson::Idle if self.no_sound => (None, "The speaker is not available".into(), "Try again"),
            Lesson::Idle => (None, "Tap a character to hear it".into(), "Start"),
            Lesson::Asked(_) => (Some('?'), "Which one was it?".into(), "Hear it again"),
            Lesson::Shown { came: Some(c), .. } => (Some(c), format!("Well done. {c} is new"), "Next"),
            Lesson::Shown { asked, given, .. } if asked == given => (Some(asked), "Right".into(), "Next"),
            Lesson::Shown { asked, given, .. } => (Some(asked), format!("It was {asked}, not {given}"), "Next"),
        };
        if let Some(all) = self.koch.overall() {
            f.label_end(cv, fp::t().caption, &format!("{all}% right"), card.0 + card.2 - layout::PAD_LG, card.1 + layout::PAD, b.ink_2);
        }
        let (big, line) = (fp::t().readout_xl, fp::t().label);
        let block = big.line + GAP + 8.0 + GAP + line.line;
        let mut y = card.1 + (ask.1 - card.1 - block) / 2.0;
        if let Some(c) = sign {
            let c = c.to_string();
            f.label_mid(cv, big, &c, card.0, card.0 + card.2, y, b.ink_1);
            y += big.line + GAP;
            if matches!(self.lesson, Lesson::Shown { .. }) {
                let pattern = c.chars().next().and_then(code::encode).unwrap_or("");
                marks(cv, pattern, card.0 + (card.2 - marks_width(pattern, 6.0)) / 2.0, y, 6.0, b.ink_1);
            }
            y += 8.0 + GAP;
        } else {
            y += (block - line.line) / 2.0;
        }
        f.label_mid(cv, line, &said, card.0, card.0 + card.2, y, b.ink_2);
        parts::key(cv, f, ask.0, ask.1, ask.2, ask.3, word, None, Tone::Strong, self.down_on(Hit::Ask));
        for (i, c) in self.koch.characters().chars().enumerate() {
            let (x, y, w, h) = answer_frame(i, n);
            let tone = match self.lesson {
                Lesson::Shown { asked, .. } if asked == c => Tone::Strong,
                Lesson::Shown { given, .. } if given == c => Tone::Fault,
                _ => Tone::Key,
            };
            let down = self.down_on(Hit::Answer(c));
            parts::key_plate(cv, fp::bounds(x, y, w, h), tone, down);
            let ink = parts::key_tones(tone, down).1;
            let (letter, small) = (fp::t().title, fp::t().fine);
            let top = y + (h - letter.line - small.line) / 2.0;
            f.label_mid(cv, letter, &c.to_string(), x, x + w, top, ink);
            let score = self.koch.accuracy(c).map_or("new".into(), |a| format!("{a}%"));
            f.label_mid(cv, small, &score, x, x + w, top + letter.line, if tone == Tone::Key { b.ink_2 } else { ink });
        }
    }
}

/// When a touch was made: its own time where it has one, or now.
fn made(e: &Event, now: Instant) -> Instant {
    let age = device::monotonic_us().saturating_sub(e.t_us);
    if e.t_us == 0 || age > 250_000 {
        return now;
    }
    now.checked_sub(Duration::from_micros(age)).unwrap_or(now)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::timing::Mark;

    fn app(name: &str) -> App {
        let dir = std::env::temp_dir().join(format!("morse-ui-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        App::new(Store::new(dir), |_| {})
    }

    fn event(kind: u16, code: u16, (x, y): (f32, f32)) -> Event {
        Event { t_us: 0, kind, code, x: fp::px(x), y: fp::px(y), value: 0 }
    }

    fn middle((x, y, w, h): Frame) -> (f32, f32) {
        (x + w / 2.0, y + h / 2.0)
    }

    fn tap(a: &mut App, hit: Hit) {
        let at = a.controls().into_iter().find(|(h, _)| *h == hit).map(|(_, f)| middle(f)).unwrap_or_else(|| panic!("{hit:?} is not on this page"));
        a.input(&event(device::TOUCH_DOWN, 0, at));
        a.input(&event(device::TOUCH_UP, 0, at));
    }

    #[test]
    fn controls_do_not_overlap_and_are_large_enough_on_every_page() {
        let mut a = app("layout");
        for (tab, paddles, level) in [(0, false, 2), (0, true, 2), (1, false, 2)].into_iter().chain((2..=40).map(|l| (2, false, l))) {
            a.set.tab = tab;
            a.set.paddles = paddles;
            a.koch.set_level(level);
            let all = a.controls();
            for (i, (hit, f)) in all.iter().enumerate() {
                assert!(f.2 >= 40.0 && f.3 >= 40.0, "{hit:?} {f:?}");
                assert!(f.0 >= 0.0 && f.0 + f.2 <= HANDSET.width && f.1 + f.3 <= FOOT + 0.01, "{hit:?} {f:?}");
                for (other, g) in &all[i + 1..] {
                    assert!(!rect(*f).touches(rect(*g)), "level {level}: {hit:?} over {other:?}");
                }
            }
            if tab == 2 {
                assert!(ask_frame(level).1 - card_frame(level).1 >= 96.0, "room for the character at level {level}");
            }
        }
    }

    #[test]
    fn two_fingers_squeeze_the_paddles_and_one_finger_rocks_between_them() {
        let mut a = app("paddles");
        a.set.paddles = true;
        let (dit, dah) = (middle(paddle_frame(false)), middle(paddle_frame(true)));
        // the phone tells of the first finger twice: as the only one, and by its number
        a.input(&event(device::TOUCH_DOWN, 0, dit));
        a.input(&event(device::MT_DOWN, 0, dit));
        assert_eq!(a.paddles, (true, false));
        a.input(&event(device::MT_DOWN, 1, dah));
        assert_eq!(a.paddles, (true, true));
        a.input(&event(device::MT_UP, 0, dit));
        a.input(&event(device::TOUCH_MOVE, 0, dah));
        assert_eq!(a.paddles, (false, true));
        a.input(&event(device::MT_UP, 1, dah));
        a.input(&event(device::TOUCH_UP, 0, dah));
        assert_eq!(a.paddles, (false, false));
        // a phone that knows one finger only
        a.input(&event(device::TOUCH_DOWN, 0, dit));
        a.input(&event(device::TOUCH_MOVE, 0, dah));
        assert_eq!(a.paddles, (false, true));
        a.input(&event(device::TOUCH_MOVE, 0, (dah.0, 300.0)));
        assert_eq!(a.paddles, (false, false), "slid off");
        a.input(&event(device::TOUCH_UP, 0, (dah.0, 300.0)));
        assert!(a.fingers.is_empty());
    }

    #[test]
    fn what_the_keyer_sends_is_read_as_text() {
        let mut a = app("keyer");
        a.set.paddles = true;
        let start = a.origin + Duration::from_secs(1);
        let at = |units: u32| start + Duration::from_millis(80) * units;
        for (from, to, mark) in [(0, 3, Mark::Dah), (4, 5, Mark::Dit), (6, 9, Mark::Dah)] {
            a.sound(Report::Begins(at(from)));
            a.sound(Report::Ends(mark, at(to)));
        }
        assert_eq!(a.decoder.pattern, "-.-");
        a.tick(at(12));
        assert_eq!(a.decoder.text, "K");
    }

    #[test]
    fn leaving_lets_go_of_the_key_and_keeps_the_settings() {
        let mut a = app("leave");
        a.input(&event(device::TOUCH_DOWN, 0, middle(PAD)));
        assert!(a.straight);
        a.set.wpm = 21;
        a.input(&Event { value: device::FOCUS_LOST, ..event(device::LIFECYCLE, 0, (0.0, 0.0)) });
        assert!(!a.straight && a.decoder.next().is_none());
        assert_eq!(a.store.settings().wpm, 21);
    }

    #[test]
    fn an_answer_is_counted_once_and_shown() {
        let mut a = app("learn");
        tap(&mut a, Hit::Tab(2));
        tap(&mut a, Hit::Answer('K'));
        assert_eq!(a.koch.overall(), None, "nothing was asked");
        tap(&mut a, Hit::Ask);
        let Lesson::Asked(c) = a.lesson else { panic!() };
        tap(&mut a, Hit::Answer(c));
        tap(&mut a, Hit::Answer(c));
        assert_eq!(a.koch.score.iter().map(|s| s.0).sum::<u32>(), 1);
        assert_eq!(a.store.progress(), a.koch, "saved at once");
        let Lesson::Shown { until, .. } = a.lesson else { panic!() };
        a.tick(until);
        assert!(matches!(a.lesson, Lesson::Asked(_)));
    }

    #[test]
    fn a_step_goes_on_while_it_is_held_and_stops_at_the_end() {
        let mut a = app("step");
        let at = middle(a.controls().into_iter().find(|(h, _)| *h == Hit::Speed(1)).unwrap().1);
        a.input(&event(device::TOUCH_DOWN, 0, at));
        assert_eq!(a.set.wpm, 16);
        for _ in 0..40 {
            a.tick(a.repeat.unwrap());
        }
        assert_eq!(a.set.wpm, 30);
        a.input(&event(device::TOUCH_UP, 0, at));
        assert_eq!((a.repeat, a.store.settings().wpm), (None, 30));
    }

    #[test]
    fn text_is_broken_at_spaces_and_no_line_is_too_wide() {
        let f = Typography::load();
        let style = fp::t().title;
        for text in ["", "E", "CQ CQ DE VIOLET THE QUICK BROWN FOX JUMPS", &"W".repeat(90), "A  B "] {
            let lines = wrap(&f, style, text, 300.0);
            assert_eq!(lines.iter().map(|l| &text[l.clone()]).collect::<String>(), text);
            assert!(lines.iter().all(|l| f.width(style, text[l.clone()].trim_end()) <= 300.0));
        }
        let text = "CQ CQ DE VIOLET THE QUICK BROWN FOX JUMPS";
        let lines = wrap(&f, style, text, 300.0);
        assert!(lines.len() > 1 && lines[..lines.len() - 1].iter().all(|l| text[l.clone()].ends_with(' ')));
    }

    /// A key pressed redraws only its part, and the picture is the same as a whole one.
    #[test]
    fn a_part_drawn_again_leaves_the_same_picture_as_the_whole() {
        let mut a = app("part");
        let (mut part, mut whole) = (Canvas::new(violet::W, violet::H), Canvas::new(violet::W, violet::H));
        let first = a.take_dirty();
        a.draw(&mut part, first);
        a.input(&event(device::TOUCH_DOWN, 0, middle(PAD)));
        let area = a.take_dirty();
        assert!(area.height() < violet::H as i32 / 2 + 300);
        a.draw(&mut part, area);
        a.draw(&mut whole, everything());
        assert!(part.px.to_vec() == whole.px.to_vec());
    }
}
