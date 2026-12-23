//! One sine tone that never clicks: every start and stop runs along half a cosine.

pub const RATE: u32 = 48_000;
/// The rise and the fall, 5 ms each: short beside the shortest dit (40 ms at 30 wpm).
pub const RAMP: u32 = RATE / 200;
pub const GAIN: f32 = 0.5;
pub const PITCH: std::ops::RangeInclusive<u32> = 400..=1000;

pub struct Oscillator {
    phase: f64,
    step: f64,
    /// Where on the ramp it is: 0 silent, `RAMP` full.
    ramp: u32,
}

impl Oscillator {
    pub fn new(hz: u32) -> Self {
        Self { phase: 0.0, step: f64::from(hz) / f64::from(RATE), ramp: 0 }
    }

    /// The pitch changes without a jump: the wave goes on from where it is.
    pub fn set_pitch(&mut self, hz: u32) {
        self.step = f64::from(hz) / f64::from(RATE);
    }

    pub fn silent(&self) -> bool {
        self.ramp == 0
    }

    /// The next sample, -1 to 1. A stop in the middle of a rise turns round where it is.
    pub fn next(&mut self, on: bool) -> f32 {
        self.ramp = if on { (self.ramp + 1).min(RAMP) } else { self.ramp.saturating_sub(1) };
        if self.ramp == 0 {
            self.phase = 0.0;
            return 0.0;
        }
        let envelope = 0.5 - 0.5 * (std::f32::consts::PI * self.ramp as f32 / RAMP as f32).cos();
        let wave = (std::f64::consts::TAU * self.phase).sin() as f32;
        self.phase = (self.phase + self.step).fract();
        GAIN * envelope * wave
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const HZ: u32 = 600;

    fn keyed(on: impl Fn(u32) -> bool, samples: u32) -> Vec<f32> {
        let mut o = Oscillator::new(HZ);
        (0..samples).map(|s| o.next(on(s))).collect()
    }

    /// How much of `hz` is in the signal.
    fn level(signal: &[f32], hz: f32) -> f32 {
        let (mut re, mut im) = (0.0, 0.0);
        for (i, s) in signal.iter().enumerate() {
            let a = std::f32::consts::TAU * hz * i as f32 / RATE as f32;
            re += s * a.cos();
            im += s * a.sin();
        }
        re.hypot(im)
    }

    #[test]
    fn no_sample_jumps_further_than_the_sine_and_its_ramp_move() {
        let most = GAIN * std::f32::consts::TAU * HZ as f32 / RATE as f32 + GAIN * std::f32::consts::PI / (2 * RAMP) as f32;
        // ordinary dits, and a key let go halfway up the rise
        for length in [1920, RAMP / 2, 1] {
            let s = keyed(|s| s % 3840 < length, 20_000);
            assert!(s.windows(2).all(|w| (w[1] - w[0]).abs() <= most * 1.001), "{length}");
        }
    }

    #[test]
    fn a_dit_spreads_far_less_than_one_that_is_switched() {
        let on = |s: u32| (500..2420).contains(&s);
        let shaped = keyed(on, 4000);
        // cut anywhere but at a zero of the wave, a switched tone clicks
        let switched: Vec<f32> = (0..4000)
            .map(|s| if on(s) { GAIN * (std::f32::consts::TAU * HZ as f32 * s as f32 / RATE as f32 + 1.0).sin() } else { 0.0 })
            .collect();
        // whole bands, as a single frequency may fall where a tone of this length has nothing
        let band = |signal: &[f32], from: usize, to: usize| (from..to).step_by(97).map(|hz| level(signal, hz as f32).powi(2)).sum::<f32>();
        for (from, to) in [(1500, 3000), (3000, 6000), (6000, 12_000)] {
            let quieter = 10.0 * (band(&switched, from, to) / band(&shaped, from, to)).log10();
            assert!(quieter > 40.0, "{from} to {to} Hz: {quieter} dB");
        }
        assert!(level(&shaped, HZ as f32) > 0.8 * level(&switched, HZ as f32));
    }

    #[test]
    fn a_mark_is_as_long_as_it_was_held() {
        // measured at half height, the rise and the fall take nothing from it and add nothing
        let mut o = Oscillator::new(HZ);
        let mut loud = 0;
        for s in 0..4000 {
            o.next(s < 1920);
            loud += u32::from(o.ramp >= RAMP / 2);
        }
        assert!((loud as i32 - 1920).abs() <= 1, "{loud}");
        assert!(o.silent());
    }
}
