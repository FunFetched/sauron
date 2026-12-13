//! Movement in the webcam's picture: where something moved, if anything did.
//!
//! Pure logic with no browser APIs, so it is unit-tested natively. The browser
//! side (`camera.rs`) hands in small RGBA frames a few times a second.
//!
//! Positions come back in -1..1 across the picture, y up, and mirrored: the
//! camera faces the viewer, so someone on the viewer's right appears on the
//! left of its picture, and the eye must look to its right to see them.

use crate::eye::V2;

pub const GRID_W: usize = 40;
pub const GRID_H: usize = 30;
const CELLS: usize = GRID_W * GRID_H;

/// A cell has moved when its brightness (0..255) changed by more than this,
/// and by more than NOISE_K times the frame's typical change, which follows
/// the sensor noise: a dim room is a noisy picture.
const MIN_DIFF: f32 = 6.0;
const NOISE_K: f32 = 6.0;
/// Fewer moved cells than this is noise.
const MIN_CELLS: usize = 4;
/// More of the picture than this changing at once is the light or the camera
/// itself, not something moving in front of it.
const MAX_FRACTION: f32 = 0.6;
/// Movement must show in this many frames in a row to be a new sighting. A
/// one-frame glitch shows in two (into it and out again), so it takes three.
const CONFIRM_FRAMES: u32 = 3;
/// How long a sighting lasts after the movement stops.
const HOLD_S: f64 = 0.8;
/// How much each new frame moves the estimate.
const FOLLOW: f32 = 0.6;
/// Time constant, in seconds, of the glide between frames, so the eye does not
/// step along at the camera's frame rate.
const GLIDE_S: f32 = 0.15;

/// Something that moved.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Blob {
    /// Its centre, weighted by how much each part changed.
    pub at: V2,
    /// The fraction of the picture that moved.
    pub size: f32,
}

/// Averages an RGBA frame down to the brightness grid. `None` if the frame is
/// too small or its data too short.
pub fn luma_grid(rgba: &[u8], w: usize, h: usize) -> Option<Vec<f32>> {
    if w < GRID_W || h < GRID_H || rgba.len() < w * h * 4 {
        return None;
    }
    let mut sum = vec![0.0f32; CELLS];
    let mut count = vec![0u32; CELLS];
    for y in 0..h {
        let row = &rgba[y * w * 4..(y + 1) * w * 4];
        let base = y * GRID_H / h * GRID_W;
        for (x, px) in row.as_chunks::<4>().0.iter().enumerate() {
            let i = base + x * GRID_W / w;
            sum[i] += 0.299 * px[0] as f32 + 0.587 * px[1] as f32 + 0.114 * px[2] as f32;
            count[i] += 1;
        }
    }
    for (s, c) in sum.iter_mut().zip(count) {
        *s /= c as f32;
    }
    Some(sum)
}

/// The middle value of a set of non-negative numbers.
fn median(v: &[f32]) -> f32 {
    let mut v = v.to_vec();
    let mid = v.len() / 2;
    *v.select_nth_unstable_by(mid, |a, b| a.total_cmp(b)).1
}

/// The gain and offset that best turn `prev` into `cur`, by least squares
/// over the cells `keep` allows.
fn fit(prev: &[f32], cur: &[f32], keep: impl Fn(usize) -> bool) -> (f32, f32) {
    let (mut n, mut sp, mut sc, mut spp, mut spc) = (0.0f32, 0.0f32, 0.0f32, 0.0f32, 0.0f32);
    for (i, (&p, &c)) in prev.iter().zip(cur).enumerate() {
        if keep(i) {
            n += 1.0;
            sp += p;
            sc += c;
            spp += p * p;
            spc += p * c;
        }
    }
    if n < 2.0 {
        return (1.0, 0.0);
    }
    let (mp, mc) = (sp / n, sc / n);
    let var = spp / n - mp * mp;
    let gain = if var > 4.0 { ((spc / n - mp * mc) / var).clamp(0.5, 2.0) } else { 1.0 };
    (gain, mc - gain * mp)
}

/// Compares two brightness grids and finds what moved between them.
pub fn detect(prev: &[f32], cur: &[f32]) -> Option<Blob> {
    debug_assert!(prev.len() == CELLS && cur.len() == CELLS);
    // The fire on the screen lights the room, and the camera keeps adjusting
    // its exposure: both brighten and dim the whole picture at once, and not
    // only in proportion. Fit the last frame to this one's light before
    // comparing them, once over everything and again leaving out whatever
    // the first fit could not explain, which is likely what moved.
    let residual = |(gain, offset): (f32, f32)| -> Vec<f32> {
        prev.iter().zip(cur).map(|(p, c)| (c - (p * gain + offset)).abs()).collect()
    };
    let rough = residual(fit(prev, cur, |_| true));
    let outlier = MIN_DIFF.max(3.0 * median(&rough));
    let diff = residual(fit(prev, cur, |i| rough[i] <= outlier));

    let threshold = MIN_DIFF.max(NOISE_K * median(&diff));
    let near = threshold * 0.5;

    let (mut changed, mut cells) = (0usize, 0usize);
    let (mut weight, mut sx, mut sy) = (0.0f32, 0.0f32, 0.0f32);
    for gy in 0..GRID_H {
        for gx in 0..GRID_W {
            let i = gy * GRID_W + gx;
            if diff[i] <= threshold {
                continue;
            }
            changed += 1;
            // A lone speck is noise; something moving changes its neighbours too.
            let joined = (gx > 0 && diff[i - 1] > near)
                || (gx + 1 < GRID_W && diff[i + 1] > near)
                || (gy > 0 && diff[i - GRID_W] > near)
                || (gy + 1 < GRID_H && diff[i + GRID_W] > near);
            if !joined {
                continue;
            }
            let w = diff[i] - threshold;
            cells += 1;
            weight += w;
            sx += w * (gx as f32 + 0.5);
            sy += w * (gy as f32 + 0.5);
        }
    }
    if cells < MIN_CELLS || changed as f32 > MAX_FRACTION * CELLS as f32 {
        return None;
    }
    let x = sx / weight / GRID_W as f32 * 2.0 - 1.0;
    let y = sy / weight / GRID_H as f32 * 2.0 - 1.0;
    Some(Blob { at: V2::new(-x, -y), size: cells as f32 / CELLS as f32 })
}

/// Turns a stream of camera frames into a steady sighting.
#[derive(Default)]
pub struct Watcher {
    prev: Option<Vec<f32>>,
    streak: u32,
    seen_at: f64,
    estimate: Option<V2>,
    shown: Option<V2>,
}

impl Watcher {
    pub fn new() -> Self {
        Self::default()
    }

    /// Forgets everything, e.g. when the camera stops.
    pub fn reset(&mut self) {
        *self = Self::new();
    }

    /// Feeds one RGBA frame, `w` by `h`, taken at `now` seconds.
    pub fn frame(&mut self, rgba: &[u8], w: usize, h: usize, now: f64) {
        let Some(cur) = luma_grid(rgba, w, h) else {
            return;
        };
        if let Some(prev) = &self.prev {
            match detect(prev, &cur) {
                Some(blob) => {
                    self.streak += 1;
                    let holding = self.estimate.is_some() && now - self.seen_at <= HOLD_S;
                    if holding || self.streak >= CONFIRM_FRAMES {
                        self.seen_at = now;
                        self.estimate = Some(match self.estimate.filter(|_| holding) {
                            Some(e) => e.lerp(blob.at, FOLLOW),
                            None => blob.at,
                        });
                    }
                }
                None => self.streak = 0,
            }
        }
        self.prev = Some(cur);
    }

    /// Where movement was seen lately, gliding smoothly from frame to frame,
    /// or `None` once nothing has moved for a moment. Call every animation
    /// frame with the time and the step since the last call.
    pub fn sighting(&mut self, now: f64, dt: f32) -> Option<V2> {
        let estimate = self.estimate.filter(|_| now - self.seen_at <= HOLD_S);
        let Some(est) = estimate else {
            self.estimate = None;
            self.shown = None;
            return None;
        };
        let shown = match self.shown {
            Some(s) => s.lerp(est, 1.0 - (-dt.max(0.0) / GLIDE_S).exp()),
            None => est,
        };
        self.shown = Some(shown);
        Some(shown)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rng::Rng;

    const W: usize = 160;
    const H: usize = 120;

    /// A dim, noisy room, optionally lit brighter or darker, with a pale square
    /// of `side` pixels whose top-left corner is at `at`.
    fn picture(rng: &mut Rng, noise: f32, light: f32, square: Option<(usize, usize)>, side: usize) -> Vec<u8> {
        let mut px = vec![0u8; W * H * 4];
        for y in 0..H {
            for x in 0..W {
                let wall = 40.0 + 25.0 * ((x as f32 * 0.07).sin() + (y as f32 * 0.05).cos());
                let lit = match square {
                    Some((sx, sy)) if (sx..sx + side).contains(&x) && (sy..sy + side).contains(&y) => 170.0,
                    _ => wall,
                };
                let v = (lit * light + rng.range(-noise, noise)).clamp(0.0, 255.0) as u8;
                let i = (y * W + x) * 4;
                px[i..i + 4].copy_from_slice(&[v, v, v, 255]);
            }
        }
        px
    }

    fn grid(px: &[u8]) -> Vec<f32> {
        luma_grid(px, W, H).unwrap()
    }

    #[test]
    fn a_still_noisy_room_is_not_movement() {
        let mut rng = Rng::new(1);
        for noise in [2.0, 10.0, 25.0] {
            let mut prev = grid(&picture(&mut rng, noise, 1.0, Some((60, 40)), 30));
            for _ in 0..200 {
                let cur = grid(&picture(&mut rng, noise, 1.0, Some((60, 40)), 30));
                assert_eq!(detect(&prev, &cur), None, "noise {noise}");
                prev = cur;
            }
        }
    }

    #[test]
    fn flickering_light_is_not_movement() {
        let mut rng = Rng::new(2);
        let mut prev = grid(&picture(&mut rng, 6.0, 1.0, Some((60, 40)), 30));
        for i in 0..100 {
            let light = 1.0 + 0.25 * (i as f32 * 1.7).sin();
            let cur = grid(&picture(&mut rng, 6.0, light, Some((60, 40)), 30));
            assert_eq!(detect(&prev, &cur), None, "light {light}");
            prev = cur;
        }
    }

    #[test]
    fn finds_what_moved_mirrored() {
        let mut rng = Rng::new(3);
        // Something moving on the left of the camera's picture is on the
        // viewer's right: the eye must look right, x > 0.
        let a = grid(&picture(&mut rng, 6.0, 1.0, Some((10, 50)), 20));
        let b = grid(&picture(&mut rng, 6.0, 1.0, Some((18, 50)), 20));
        let blob = detect(&a, &b).expect("movement");
        assert!(blob.at.x > 0.6 && blob.at.x < 0.9, "{blob:?}");
        assert!(blob.at.y.abs() < 0.15, "{blob:?}");
        // High in the picture is up.
        let a = grid(&picture(&mut rng, 6.0, 1.0, Some((120, 5)), 20));
        let b = grid(&picture(&mut rng, 6.0, 1.0, Some((126, 8)), 20));
        let blob = detect(&a, &b).expect("movement");
        assert!(blob.at.x < -0.4 && blob.at.y > 0.6, "{blob:?}");
    }

    #[test]
    fn light_that_lifts_the_blacks_is_not_movement() {
        // Cameras' exposure and tone curves do not scale every brightness alike.
        let mut rng = Rng::new(7);
        let lit = |rng: &mut Rng, k: f32| {
            let mut px = picture(rng, 6.0, 1.0, Some((60, 40)), 30);
            for (i, v) in px.iter_mut().enumerate() {
                if i % 4 != 3 {
                    *v = (*v as f32 * k + 22.0 * (k - 1.0)).clamp(0.0, 255.0) as u8;
                }
            }
            px
        };
        let mut prev = grid(&lit(&mut rng, 1.0));
        for i in 0..100 {
            let k = 1.0 + 0.2 * (i as f32 * 1.7).sin();
            let cur = grid(&lit(&mut rng, k));
            assert_eq!(detect(&prev, &cur), None, "light {k}");
            prev = cur;
        }
        // And movement under that light is still seen.
        let a = grid(&lit(&mut rng, 0.85));
        let mut b = picture(&mut rng, 6.0, 1.0, Some((70, 40)), 30);
        for (i, v) in b.iter_mut().enumerate() {
            if i % 4 != 3 {
                *v = (*v as f32 * 1.15 + 22.0 * 0.15).clamp(0.0, 255.0) as u8;
            }
        }
        let blob = detect(&a, &grid(&b)).expect("movement");
        assert!(blob.at.x.abs() < 0.3, "{blob:?}");
    }

    #[test]
    fn a_change_of_the_whole_picture_is_not_movement() {
        let mut rng = Rng::new(4);
        let a = grid(&picture(&mut rng, 6.0, 1.0, None, 0));
        let mut b = picture(&mut rng, 6.0, 1.0, None, 0);
        for (i, v) in b.iter_mut().enumerate() {
            if i % 4 != 3 {
                *v = 255 - *v; // the camera pointed somewhere else entirely
            }
        }
        assert_eq!(detect(&a, &grid(&b)), None);
    }

    #[test]
    fn a_glitch_is_not_a_sighting() {
        let mut rng = Rng::new(5);
        let mut w = Watcher::new();
        for i in 0..8 {
            let square = if i == 3 { Some((20, 20)) } else { Some((70, 50)) };
            let now = 0.1 * i as f64;
            w.frame(&picture(&mut rng, 6.0, 1.0, square, 20), W, H, now);
            assert_eq!(w.sighting(now, 0.1), None, "frame {i}");
        }
    }

    #[test]
    fn follows_movement_and_lets_go_when_it_stops() {
        let mut rng = Rng::new(6);
        let mut w = Watcher::new();
        let mut now = 0.0;
        let mut seen = None;
        // A square sliding across the left of the picture, then stopping.
        for i in 0..20 {
            now = 0.1 * i as f64;
            let x = 10 + 4 * i.min(8);
            w.frame(&picture(&mut rng, 6.0, 1.0, Some((x, 40)), 20), W, H, now);
            let s = w.sighting(now, 0.1);
            match i {
                0..=2 => assert_eq!(s, None, "too soon to be sure, frame {i}"),
                3..=8 => seen = Some(s.expect("moving")),
                9..=15 => assert!(s.is_some(), "holds a moment after it stops, frame {i}"),
                16 => {}
                _ => assert_eq!(s, None, "let go, frame {i}"),
            }
        }
        let at = seen.unwrap();
        // It ends its slide about a third of the way in from the left, a little above the middle.
        assert!(at.x > 0.25 && at.x < 0.55 && at.y > 0.05 && at.y < 0.3, "{at:?} at {now}");
    }
}
