//! The eye's behaviour: where it looks, how wide the slit is, how hot it burns.
//!
//! Pure logic with no browser APIs, so it is unit-tested natively.
//! Gaze is expressed in a unit disc: (0, 0) looks straight out of the screen,
//! the rim is as far as the pupil can travel inside the eye.

use std::ops::{Add, Mul, Sub};

use crate::rng::Rng;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct V2 {
    pub x: f32,
    pub y: f32,
}

impl V2 {
    pub const ZERO: V2 = V2 { x: 0.0, y: 0.0 };

    pub fn new(x: f32, y: f32) -> Self {
        V2 { x, y }
    }

    pub fn len(self) -> f32 {
        (self.x * self.x + self.y * self.y).sqrt()
    }

    pub fn clamp_len(self, max: f32) -> V2 {
        let l = self.len();
        if l > max { self * (max / l) } else { self }
    }

    pub fn lerp(self, to: V2, t: f32) -> V2 {
        self + (to - self) * t
    }
}

impl Add for V2 {
    type Output = V2;
    fn add(self, o: V2) -> V2 {
        V2::new(self.x + o.x, self.y + o.y)
    }
}

impl Sub for V2 {
    type Output = V2;
    fn sub(self, o: V2) -> V2 {
        V2::new(self.x - o.x, self.y - o.y)
    }
}

impl Mul<f32> for V2 {
    type Output = V2;
    fn mul(self, s: f32) -> V2 {
        V2::new(self.x * s, self.y * s)
    }
}

/// A pointer returning after this long unseen is "noticed": the slit snaps
/// shut and the fire surges.
pub const NOTICE_AFTER_S: f32 = 8.0;
const MAX_FLARE: f32 = 1.6;

/// What happened this frame, for the soundscape.
#[derive(Clone, Copy, Debug, Default)]
pub struct Events {
    /// The eye just caught sight of the pointer after a long absence.
    pub noticed: bool,
    /// Strength of a sudden surge of the flames, 0 when none.
    pub surge: f32,
}

/// What the renderer needs.
#[derive(Clone, Copy, Debug)]
pub struct Look {
    pub gaze: V2,
    /// Slit width multiplier: 1 is relaxed, < 1 narrowed, > 1 dilated.
    pub pupil: f32,
    /// Fire intensity above its resting state, 0 ..= MAX_FLARE.
    pub flare: f32,
}

#[derive(Clone, Copy, Debug)]
enum Mode {
    /// Holds on one spot, with small involuntary corrections.
    Fixate { left: f32, micro_in: f32, anchor: V2 },
    /// A slow searchlight pan across the land.
    Sweep { from: V2, to: V2, t: f32, dur: f32 },
    /// Looks straight out at the viewer.
    Stare { left: f32 },
    /// Follows the pointer.
    Track,
}

pub struct Eye {
    pos: V2,
    vel: V2,
    target: V2,
    mode: Mode,
    pupil: f32,
    flare: f32,
    clock: f64,
    since_pointer: f32,
    constrict: f32,
    next_surge: f32,
}

impl Eye {
    pub fn new(rng: &mut Rng) -> Self {
        Eye {
            pos: V2::ZERO,
            vel: V2::ZERO,
            target: V2::ZERO,
            mode: Mode::Stare { left: 3.0 },
            pupil: 1.0,
            flare: 0.0,
            clock: 0.0,
            // The first sighting of the pointer is noticed.
            since_pointer: NOTICE_AFTER_S,
            constrict: 0.0,
            next_surge: rng.range(6.0, 20.0),
        }
    }

    /// Advances the eye by `dt` seconds. `pointer` is the gaze the pointer
    /// asks for, or `None` when nobody has moved it lately.
    pub fn update(&mut self, dt: f32, pointer: Option<V2>, rng: &mut Rng) -> Events {
        let mut ev = Events::default();
        if !(dt > 0.0) {
            return ev;
        }
        self.clock += dt as f64;

        match pointer {
            Some(p) => {
                if !matches!(self.mode, Mode::Track) {
                    if self.since_pointer >= NOTICE_AFTER_S {
                        ev.noticed = true;
                        ev.surge = 0.8;
                        self.flare += 0.8;
                        self.constrict = 1.6;
                    }
                    self.mode = Mode::Track;
                }
                self.since_pointer = 0.0;
                self.target = p.clamp_len(1.0);
            }
            None => {
                self.since_pointer += dt;
                if matches!(self.mode, Mode::Track) {
                    // Lingers where it last saw you, then resumes the search.
                    let anchor = self.target;
                    self.mode = Mode::Fixate { left: rng.range(1.5, 3.0), micro_in: 0.6, anchor };
                }
            }
        }

        let mut done = false;
        match &mut self.mode {
            Mode::Fixate { left, micro_in, anchor } => {
                *left -= dt;
                *micro_in -= dt;
                if *micro_in <= 0.0 {
                    *micro_in = rng.range(0.35, 1.3);
                    let jitter = V2::new(rng.range(-0.05, 0.05), rng.range(-0.04, 0.04));
                    self.target = (*anchor + jitter).clamp_len(1.0);
                }
                done = *left <= 0.0;
            }
            Mode::Sweep { from, to, t, dur } => {
                *t += dt;
                let s = smoothstep(*t / *dur);
                // The searchlight sags towards the land mid-pan.
                let sag = (s * std::f32::consts::PI).sin() * 0.15;
                self.target = (from.lerp(*to, s) - V2::new(0.0, sag)).clamp_len(1.0);
                done = *t >= *dur;
            }
            Mode::Stare { left } => {
                *left -= dt;
                self.target = V2::ZERO;
                done = *left <= 0.0;
            }
            Mode::Track => {}
        }
        if done {
            self.mode = self.choose(rng);
        }

        let omega = match self.mode {
            Mode::Track => 24.0, // follows the pointer within ~0.17 s
            Mode::Fixate { .. } => 20.0,
            Mode::Sweep { .. } => 7.0,
            Mode::Stare { .. } => 9.0,
        };
        spring(&mut self.pos.x, &mut self.vel.x, self.target.x, omega, dt);
        spring(&mut self.pos.y, &mut self.vel.y, self.target.y, omega, dt);
        self.pos = self.pos.clamp_len(1.05);

        // The slit: snaps shut quickly, opens slowly, like a real pupil.
        let relaxed = match self.mode {
            Mode::Track => 0.72,
            Mode::Stare { .. } => 0.55,
            Mode::Sweep { .. } => 1.2,
            Mode::Fixate { .. } => 1.0,
        };
        let want = if self.constrict > 0.0 { 0.38 } else { relaxed };
        self.constrict = (self.constrict - dt).max(0.0);
        let rate = if want < self.pupil { 7.0 } else { 1.2 };
        self.pupil += (want - self.pupil) * (1.0 - (-rate * dt).exp());

        // The fire: settles towards a resting heat, with occasional surges.
        let rest = match self.mode {
            Mode::Stare { .. } => 0.35,
            Mode::Track => 0.18,
            _ => 0.0,
        };
        let rate = if self.flare > rest { 0.7 } else { 1.5 };
        self.flare += (rest - self.flare) * (1.0 - (-rate * dt).exp());
        self.next_surge -= dt;
        if self.next_surge <= 0.0 {
            self.next_surge = rng.range(8.0, 26.0);
            let amount = rng.range(0.25, 0.65);
            self.flare += amount;
            ev.surge = ev.surge.max(amount);
        }
        self.flare = self.flare.clamp(0.0, MAX_FLARE);

        ev
    }

    /// Stokes the fire from outside, e.g. to mask a discontinuity.
    pub fn kindle(&mut self, amount: f32) {
        self.flare = (self.flare + amount).clamp(0.0, MAX_FLARE);
    }

    pub fn look(&self) -> Look {
        let c = self.clock;
        // A faint tremor keeps the gaze alive even when it holds still.
        let tremor = V2::new(
            ((c * 23.7).sin() * 0.6 + (c * 41.3).sin() * 0.4) as f32 * 0.006,
            ((c * 29.1).sin() * 0.5 + (c * 37.9).sin() * 0.5) as f32 * 0.005,
        );
        let breathe = 1.0 + 0.06 * ((c * 0.8).sin() as f32);
        let glare = 1.0 - 0.12 * self.flare.min(1.0);
        Look {
            gaze: self.pos + tremor,
            pupil: (self.pupil * breathe * glare).max(0.2),
            flare: self.flare,
        }
    }

    fn choose(&mut self, rng: &mut Rng) -> Mode {
        let r = rng.f32();
        if r < 0.12 {
            Mode::Stare { left: rng.range(3.0, 6.5) }
        } else if r < 0.45 {
            let side = if self.target.x > 0.0 { -1.0 } else { 1.0 };
            let to = V2::new(side * rng.range(0.45, 0.95), rng.range(-0.5, 0.3)).clamp_len(1.0);
            Mode::Sweep { from: self.target, to, t: 0.0, dur: rng.range(4.0, 9.0) }
        } else {
            let anchor = V2::new(rng.range(-0.95, 0.95), rng.range(-0.6, 0.45)).clamp_len(1.0);
            self.target = anchor;
            Mode::Fixate { left: rng.range(1.2, 4.5), micro_in: rng.range(0.3, 0.9), anchor }
        }
    }
}

fn smoothstep(x: f32) -> f32 {
    let x = x.clamp(0.0, 1.0);
    x * x * (3.0 - 2.0 * x)
}

/// Exact critically damped spring step: stable for any `dt`.
fn spring(x: &mut f32, v: &mut f32, target: f32, omega: f32, dt: f32) {
    let x0 = *x - target;
    let decay = (-omega * dt).exp();
    let k = (*v + omega * x0) * dt;
    *x = target + (x0 + k) * decay;
    *v = (*v - omega * k) * decay;
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(eye: &mut Eye, rng: &mut Rng, seconds: f32, dt: f32, pointer: Option<V2>) -> Events {
        let mut any = Events::default();
        let mut t = 0.0;
        while t < seconds {
            let ev = eye.update(dt, pointer, rng);
            any.noticed |= ev.noticed;
            any.surge = any.surge.max(ev.surge);
            t += dt;
        }
        any
    }

    #[test]
    fn stays_bounded_over_a_long_evening() {
        let mut rng = Rng::new(7);
        let mut eye = Eye::new(&mut rng);
        let mut t = 0.0f32;
        let mut pointer = None;
        // Six hours with jittery frame times and someone occasionally poking at it.
        while t < 6.0 * 3600.0 {
            let dt = [1.0 / 144.0, 1.0 / 60.0, 1.0 / 30.0, 0.1][rng.index(4)];
            if rng.chance(0.001) {
                pointer = if pointer.is_some() {
                    None
                } else {
                    Some(V2::new(rng.range(-3.0, 3.0), rng.range(-3.0, 3.0)))
                };
            }
            eye.update(dt, pointer, &mut rng);
            let l = eye.look();
            assert!(l.gaze.x.is_finite() && l.gaze.y.is_finite());
            assert!(l.gaze.len() <= 1.07, "gaze escaped: {:?}", l.gaze);
            assert!((0.2..=1.6).contains(&l.pupil), "pupil out of range: {}", l.pupil);
            assert!((0.0..=MAX_FLARE).contains(&l.flare));
            t += dt;
        }
    }

    #[test]
    fn notices_a_pointer_returning_after_a_while() {
        let mut rng = Rng::new(1);
        let mut eye = Eye::new(&mut rng);
        run(&mut eye, &mut rng, 10.0, 1.0 / 60.0, None);
        let ev = eye.update(1.0 / 60.0, Some(V2::new(0.5, 0.0)), &mut rng);
        assert!(ev.noticed);
        // Continued movement is tracking, not a fresh sighting.
        let ev = eye.update(1.0 / 60.0, Some(V2::new(0.6, 0.0)), &mut rng);
        assert!(!ev.noticed);
        // A brief absence is not long enough to be noticed again.
        run(&mut eye, &mut rng, 2.0, 1.0 / 60.0, None);
        let ev = eye.update(1.0 / 60.0, Some(V2::new(0.6, 0.0)), &mut rng);
        assert!(!ev.noticed);
    }

    #[test]
    fn follows_the_pointer_and_narrows() {
        let mut rng = Rng::new(3);
        let mut eye = Eye::new(&mut rng);
        run(&mut eye, &mut rng, 10.0, 1.0 / 60.0, None);
        let relaxed = eye.look().pupil;
        run(&mut eye, &mut rng, 0.5, 1.0 / 60.0, Some(V2::new(-0.8, 0.3)));
        let l = eye.look();
        assert!((l.gaze - V2::new(-0.8, 0.3)).len() < 0.05, "gaze {:?}", l.gaze);
        assert!(l.pupil < relaxed * 0.75, "pupil {} vs relaxed {}", l.pupil, relaxed);
    }

    #[test]
    fn ignores_bad_frame_times() {
        let mut rng = Rng::new(5);
        let mut eye = Eye::new(&mut rng);
        eye.update(f32::NAN, None, &mut rng);
        eye.update(-1.0, None, &mut rng);
        let l = eye.look();
        assert!(l.gaze.x.is_finite() && l.pupil.is_finite());
    }
}
