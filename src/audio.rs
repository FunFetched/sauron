//! A procedural soundscape of a great fire. From the top down: a seething grain
//! of countless tiny crackles, with louder snaps and pops standing out of it; a
//! broad bright roar, the wall of sound of a forest fire; a darker roar and a
//! rolling rumble beneath; deep whumps; and a low drone under everything. Every
//! sample is synthesised here; there are no files.
//!
//! The balance is tuned against recordings of real wildfires, which carry about
//! equal energy in every octave from 500 Hz to 8 kHz and are grainy, not smooth.
//!
//! Browsers only allow audio after a user gesture, so this is built on the
//! first click.

use std::f32::consts::PI;

use wasm_bindgen::JsValue;
use web_sys::{
    AudioBuffer, AudioBufferSourceNode, AudioContext, AudioContextState, AudioNode, AudioParam,
    BiquadFilterNode, BiquadFilterType, GainNode, OscillatorType, WaveShaperNode,
};

use crate::eye::Events;
use crate::rng::Rng;

const VOLUME: f32 = 0.75;
/// Level of the bright roar and of the crackling grain when the fire is at rest.
const WALL_REST: f32 = 0.06;
const GRAIN_REST: f32 = 0.1;
/// How heavy the low end is: scales the rumble and the whumps together.
const RUMBLE: f32 = 2.0;
/// Level of the rumble when the fire is at rest, and of a full-strength whump.
const RUMBLE_REST: f32 = 0.5;
const WHUMP_LEVEL: f32 = 0.8;
/// The low end is softly held under this level, whatever piles up.
const LOW_CEILING: f32 = 1.25;
const CRACKLE_VARIANTS: usize = 4;
const WHUMP_VARIANTS: usize = 8;

pub struct Soundscape {
    ctx: AudioContext,
    master: GainNode,
    roar_gain: GainNode,
    roar_filter: BiquadFilterNode,
    wall_gain: GainNode,
    grain_gain: GainNode,
    rumble_gain: GainNode,
    rumble_filter: BiquadFilterNode,
    low_bus: BiquadFilterNode,
    drone_gain: GainNode,
    crackle_bus: GainNode,
    crackles: Vec<AudioBuffer>,
    whumps: Vec<AudioBuffer>,
    muted: bool,
    param_in: f32,
    gust: f32,
    gust_target: f32,
}

impl Soundscape {
    pub fn new(rng: &mut Rng) -> Result<Self, JsValue> {
        let ctx = AudioContext::new()?;
        let now = ctx.current_time();

        // A safety net for the loudest snaps only. Set any lower and every crack would duck
        // the roar behind it.
        let limiter = ctx.create_dynamics_compressor()?;
        limiter.threshold().set_value(-2.0);
        limiter.knee().set_value(4.0);
        limiter.ratio().set_value(12.0);
        limiter.attack().set_value(0.002);
        limiter.release().set_value(0.12);
        // The limiter lets the first couple of milliseconds of a snap through, so a last soft
        // ceiling makes sure nothing ever reaches full scale.
        let ceiling = shaper(&ctx, |x| {
            let over = x.abs() - 0.6;
            if over <= 0.0 { x } else { x.signum() * (0.6 + 0.35 * (over / 0.35).tanh()) }
        })?;
        chain(&[&limiter, &ceiling, &ctx.destination()])?;

        let master = ctx.create_gain()?;
        master.gain().set_value(0.0);
        master.gain().set_target_at_time(VOLUME, now, 1.0)?;
        master.connect_with_audio_node(&limiter)?;

        // Two slow, wandering signals shape how the fire heaves: long swells, and a quicker
        // roll within them. Their loops are of unrelated lengths, so the pattern takes some
        // twenty minutes to come round again.
        let swell = turbulence(&ctx, rng, 47.0, 0.07, 0.6, 0.4)?;
        let roll = turbulence(&ctx, rng, 31.0, 0.8, 5.0, 0.4)?;
        swell.start()?;
        roll.start()?;

        // The roar: deep brown noise through a lowpass that opens as the fire surges. It
        // breathes with the swells, so the whole fire heaves together.
        let roar_filter = filter(&ctx, BiquadFilterType::Lowpass, 300.0, 0.5)?;
        let roar_gain = gain(&ctx, 0.5)?;
        let roar_swell = gain(&ctx, 0.65)?;
        modulate(&ctx, &swell, 0.35, &roar_swell.gain())?;
        let roar = looped_noise(&ctx, rng, 6.0, Colour::Brown, 2, 0.5)?;
        chain(&[&roar, &roar_filter, &roar_gain, &roar_swell, &master])?;
        roar.start()?;

        // Everything heavy shares one bus. A highpass, so nothing below hearing eats headroom
        // or shoves speaker cones about; then a soft ceiling, so that a swell, a surge and a
        // whump landing together round off into a growl and never clip.
        let low_bus = filter(&ctx, BiquadFilterType::Highpass, 30.0, 0.7)?;
        let low_ceiling = shaper(&ctx, |x| LOW_CEILING * (x / LOW_CEILING).tanh())?;
        chain(&[&low_bus, &low_ceiling, &master])?;

        // The rumble: a deep band of noise that rolls and swells like a furnace. It is mono,
        // because bass that differs between the ears sounds hollow, not heavy.
        let rumble = looped_noise(&ctx, rng, 6.5, Colour::Pink, 1, 0.0)?;
        let rumble_filter = filter(&ctx, BiquadFilterType::Lowpass, 170.0, 0.6)?;
        // A second, fixed lowpass steepens the slope and keeps the rumble out of the midrange.
        let rumble_ceiling = filter(&ctx, BiquadFilterType::Lowpass, 260.0, 0.7)?;
        let rumble_swell = gain(&ctx, 0.0)?;
        swell.connect_with_audio_param(&rumble_swell.gain())?;
        let rumble_roll = gain(&ctx, 0.0)?;
        roll.connect_with_audio_param(&rumble_roll.gain())?;
        let rumble_gain = gain(&ctx, RUMBLE_REST * RUMBLE)?;
        chain(&[&rumble, &rumble_filter, &rumble_ceiling, &rumble_swell, &rumble_roll, &rumble_gain, &low_bus])?;
        rumble.start()?;

        // The wall: the broad bright roar of a forest fire, and the part of it that every
        // speaker can play. Pink noise has equal energy in each octave, as real fires do from
        // about 500 Hz up. A faint, wide resonance drifts through it with the swells. Keep it
        // faint and nearly still: noise with an emphasis that moves is the sound of wind.
        let wall = looped_noise(&ctx, rng, 7.0, Colour::Pink, 2, 0.3)?;
        let wall_floor = filter(&ctx, BiquadFilterType::Highpass, 420.0, 0.6)?;
        let wall_top = filter(&ctx, BiquadFilterType::Lowpass, 9000.0, 0.6)?;
        let wall_voice = filter(&ctx, BiquadFilterType::Peaking, 700.0, 0.7)?;
        wall_voice.gain().set_value(2.0);
        modulate(&ctx, &swell, 200.0, &wall_voice.frequency())?;
        let wall_swell = gain(&ctx, 0.65)?;
        modulate(&ctx, &swell, 0.35, &wall_swell.gain())?;
        let wall_roll = gain(&ctx, 0.75)?;
        modulate(&ctx, &roll, 0.25, &wall_roll.gain())?;
        let wall_gain = gain(&ctx, WALL_REST)?;
        chain(&[&wall, &wall_floor, &wall_top, &wall_voice, &wall_swell, &wall_roll, &wall_gain, &master])?;
        wall.start()?;

        // The grain: the seethe of countless small things burning, quickening with the roll.
        let grain = grain_loop(&ctx, rng, 10.0)?;
        let grain_floor = filter(&ctx, BiquadFilterType::Highpass, 1200.0, 0.7)?;
        let grain_top = filter(&ctx, BiquadFilterType::Lowpass, 9000.0, 0.5)?;
        let grain_roll = gain(&ctx, 0.7)?;
        modulate(&ctx, &roll, 0.3, &grain_roll.gain())?;
        let grain_gain = gain(&ctx, GRAIN_REST)?;
        chain(&[&grain, &grain_floor, &grain_top, &grain_roll, &grain_gain, &master])?;
        grain.start()?;

        // The drone: two detuned saws beating slowly over a sub, kept dark.
        let drone_filter = filter(&ctx, BiquadFilterType::Lowpass, 150.0, 1.5)?;
        let drone_gain = gain(&ctx, 0.0)?;
        drone_gain.gain().set_target_at_time(0.07, now, 3.0)?;
        chain(&[&drone_filter, &drone_gain, &master])?;
        for (freq, kind, level) in [
            (55.0, OscillatorType::Sawtooth, 0.5),
            (55.37, OscillatorType::Sawtooth, 0.5),
            (27.5, OscillatorType::Sine, 0.9),
        ] {
            let osc = ctx.create_oscillator()?;
            osc.set_type(kind);
            osc.frequency().set_value(freq);
            let g = gain(&ctx, level)?;
            chain(&[&osc, &g, &drone_filter])?;
            osc.start()?;
        }
        // Let the drone's filter wander so it never sits still.
        let lfo = ctx.create_oscillator()?;
        lfo.frequency().set_value(0.043);
        let depth = gain(&ctx, 45.0)?;
        lfo.connect_with_audio_node(&depth)?;
        depth.connect_with_audio_param(&drone_filter.frequency())?;
        lfo.start()?;

        let crackle_bus = gain(&ctx, 0.9)?;
        crackle_bus.connect_with_audio_node(&master)?;
        let crackles = (0..CRACKLE_VARIANTS)
            .map(|i| crackle(&ctx, rng, i % 4 == 0))
            .collect::<Result<Vec<_>, _>>()?;
        let whumps = (0..WHUMP_VARIANTS).map(|_| whump(&ctx, rng)).collect::<Result<Vec<_>, _>>()?;

        let _ = ctx.resume();

        Ok(Soundscape {
            ctx,
            master,
            roar_gain,
            roar_filter,
            wall_gain,
            grain_gain,
            rumble_gain,
            rumble_filter,
            low_bus,
            drone_gain,
            crackle_bus,
            crackles,
            whumps,
            muted: false,
            param_in: 0.0,
            gust: 0.0,
            gust_target: 0.0,
        })
    }

    pub fn muted(&self) -> bool {
        self.muted
    }

    pub fn set_muted(&mut self, muted: bool) {
        self.muted = muted;
        let level = if muted { 0.0 } else { VOLUME };
        let _ = self.master.gain().set_target_at_time(level, self.ctx.current_time(), 0.25);
        if !muted {
            let _ = self.ctx.resume();
        }
    }

    /// Called when the page is hidden or shown again.
    pub fn set_suspended(&self, suspended: bool) {
        let _ = if suspended { self.ctx.suspend() } else { self.ctx.resume() };
    }

    pub fn update(&mut self, dt: f32, flare: f32, events: Events, rng: &mut Rng) {
        if self.muted || self.ctx.state() != AudioContextState::Running {
            return;
        }
        let now = self.ctx.current_time();
        let flare = flare.min(1.5);

        // Crackles arrive as a Poisson process, faster when the fire is hot.
        let rate = 5.0 + 9.0 * flare;
        if rng.chance(1.0 - (-rate * dt).exp()) {
            let when = now + 0.02 + rng.range(0.0, dt) as f64;
            if rng.chance(0.12) {
                self.burst(when, rng.range(3.0, 8.0) as usize, rng);
            } else {
                self.crackle(when, 1.0, rng);
            }
        }
        // Whumps: pockets of gas catching deep in the fire, more often when it is hot.
        let rate = 0.2 + 0.8 * flare;
        if rng.chance(1.0 - (-rate * dt).exp()) {
            self.whump(now + 0.02 + rng.range(0.0, dt) as f64, rng.range(0.25, 0.7), rng);
        }
        if events.surge > 0.0 {
            self.burst(now + 0.03, (4.0 + events.surge * 8.0) as usize, rng);
            self.whump(now + 0.03, 0.6 + 0.5 * events.surge.min(1.0), rng);
        }
        if events.noticed {
            let _ = self.boom(now + 0.02);
        }

        // Slow parameter changes at ~10 Hz keep the automation timeline small.
        self.param_in -= dt;
        if self.param_in <= 0.0 {
            self.param_in = 0.1;
            if rng.chance(0.08) {
                self.gust_target = rng.range(-1.0, 1.0);
            }
            self.gust += (self.gust_target - self.gust) * 0.15;
            let level = 0.42 + 0.08 * self.gust + 0.45 * flare;
            // The filter barely moves. A roar whose edge sweeps up and down sounds like wind.
            let cutoff = 290.0 + 40.0 * self.gust + 300.0 * flare;
            let _ = self.roar_gain.gain().set_target_at_time(level, now, 0.25);
            let _ = self.roar_filter.frequency().set_target_at_time(cutoff, now, 0.25);
            let wall = WALL_REST * (1.0 + 0.1 * self.gust + 0.45 * flare);
            let _ = self.wall_gain.gain().set_target_at_time(wall, now, 0.25);
            let _ = self.grain_gain.gain().set_target_at_time(GRAIN_REST * (1.0 + 0.6 * flare), now, 0.25);
            let rumble = RUMBLE * (RUMBLE_REST + 0.15 * self.gust + 0.4 * flare);
            let _ = self.rumble_gain.gain().set_target_at_time(rumble, now, 0.3);
            let depth = 170.0 + 30.0 * self.gust + 150.0 * flare;
            let _ = self.rumble_filter.frequency().set_target_at_time(depth, now, 0.3);
            let _ = self.drone_gain.gain().set_target_at_time(0.07 + 0.09 * flare, now, 0.6);
        }
    }

    fn burst(&self, start: f64, count: usize, rng: &mut Rng) {
        let mut when = start;
        for _ in 0..count {
            self.crackle(when, 0.8, rng);
            when += rng.range(0.012, 0.07) as f64;
        }
    }

    fn crackle(&self, when: f64, loudness: f32, rng: &mut Rng) {
        let _ = self.try_crackle(when, loudness, rng);
    }

    fn try_crackle(&self, when: f64, loudness: f32, rng: &mut Rng) -> Result<(), JsValue> {
        let buffer = &self.crackles[rng.index(self.crackles.len())];
        let src = self.ctx.create_buffer_source()?;
        src.set_buffer(Some(buffer));
        src.playback_rate().set_value(rng.range(0.6, 1.5));
        // Mostly quiet ticks, occasionally a sharp snap.
        let level = (0.04 + 0.95 * rng.f32().powi(3)) * loudness;
        let g = gain(&self.ctx, level)?;
        let pan = self.ctx.create_stereo_panner()?;
        pan.pan().set_value(rng.range(-0.7, 0.7));
        chain(&[&src, &g, &pan, &self.crackle_bus])?;
        src.start_with_when(when)?;
        Ok(())
    }

    fn whump(&self, when: f64, loudness: f32, rng: &mut Rng) {
        let _ = self.try_whump(when, loudness, rng);
    }

    fn try_whump(&self, when: f64, loudness: f32, rng: &mut Rng) -> Result<(), JsValue> {
        let buffer = &self.whumps[rng.index(self.whumps.len())];
        let src = self.ctx.create_buffer_source()?;
        src.set_buffer(Some(buffer));
        src.playback_rate().set_value(rng.range(0.7, 1.2));
        let g = gain(&self.ctx, WHUMP_LEVEL * RUMBLE * loudness)?;
        let pan = self.ctx.create_stereo_panner()?;
        pan.pan().set_value(rng.range(-0.35, 0.35));
        chain(&[&src, &g, &pan, &self.low_bus])?;
        src.start_with_when(when)?;
        Ok(())
    }

    /// A deep falling boom: the Eye has seen you.
    fn boom(&self, when: f64) -> Result<(), JsValue> {
        let osc = self.ctx.create_oscillator()?;
        osc.frequency().set_value_at_time(85.0, when)?;
        osc.frequency().exponential_ramp_to_value_at_time(36.0, when + 1.6)?;
        let g = gain(&self.ctx, 0.0)?;
        g.gain().set_value_at_time(0.0, when)?;
        g.gain().linear_ramp_to_value_at_time(0.55, when + 0.06)?;
        g.gain().set_target_at_time(0.0, when + 0.3, 0.7)?;
        chain(&[&osc, &g, &self.master])?;
        osc.start_with_when(when)?;
        osc.stop_with_when(when + 4.0)?;
        Ok(())
    }
}

fn gain(ctx: &AudioContext, level: f32) -> Result<GainNode, JsValue> {
    let g = ctx.create_gain()?;
    g.gain().set_value(level);
    Ok(g)
}

fn filter(ctx: &AudioContext, kind: BiquadFilterType, freq: f32, q: f32) -> Result<BiquadFilterNode, JsValue> {
    let f = ctx.create_biquad_filter()?;
    f.set_type(kind);
    f.frequency().set_value(freq);
    f.q().set_value(q);
    Ok(f)
}

/// Adds `depth` times a control signal to a parameter, on top of the value it already has.
fn modulate(ctx: &AudioContext, signal: &AudioNode, depth: f32, param: &AudioParam) -> Result<(), JsValue> {
    let scaled = gain(ctx, depth)?;
    signal.connect_with_audio_node(&scaled)?;
    scaled.connect_with_audio_param(param)?;
    Ok(())
}

/// A memoryless transfer curve, given as a function over -1 ..= 1.
fn shaper(ctx: &AudioContext, curve: impl Fn(f32) -> f32) -> Result<WaveShaperNode, JsValue> {
    let node = ctx.create_wave_shaper()?;
    let mut table: Vec<f32> = (0..=2048).map(|i| curve(i as f32 / 1024.0 - 1.0)).collect();
    node.set_curve_opt_f32_slice(Some(&mut table));
    Ok(node)
}

fn chain(nodes: &[&AudioNode]) -> Result<(), JsValue> {
    for pair in nodes.windows(2) {
        pair[0].connect_with_audio_node(pair[1])?;
    }
    Ok(())
}

enum Colour {
    Brown,
    Pink,
}

/// A noise loop of one or two channels. `spread` sets how much two channels differ: 0 is
/// the same noise in each (dead centre), 1 is unrelated noise (wide and diffuse). Real fires
/// sit around 0.3.
fn looped_noise(
    ctx: &AudioContext,
    rng: &mut Rng,
    seconds: f32,
    colour: Colour,
    channels: u32,
    spread: f32,
) -> Result<AudioBufferSourceNode, JsValue> {
    let sr = ctx.sample_rate();
    let len = (seconds * sr) as usize;
    let fade = (0.5 * sr) as usize;
    let buffer = ctx.create_buffer(channels, len as u32, sr)?;
    let a = seamless(&noise(rng, len + fade, &colour), len);
    if channels == 1 {
        buffer.copy_to_channel(&a, 0)?;
    } else {
        // Two unrelated noises, each leaning to one side and bleeding into the other. How far
        // they bleed sets how alike the two channels are.
        let b = seamless(&noise(rng, len + fade, &colour), len);
        let lean = (1.0 - spread).clamp(0.0, 1.0).asin() / 2.0;
        let (near, far) = (lean.cos(), lean.sin());
        let left: Vec<f32> = a.iter().zip(&b).map(|(a, b)| a * near + b * far).collect();
        let right: Vec<f32> = a.iter().zip(&b).map(|(a, b)| a * far + b * near).collect();
        buffer.copy_to_channel(&left, 0)?;
        buffer.copy_to_channel(&right, 1)?;
    }
    looping(ctx, &buffer)
}

/// Folds the tail of `raw` (everything past `len`) into its start with an equal-power
/// crossfade, so the first `len` samples loop without a click.
fn seamless(raw: &[f32], len: usize) -> Vec<f32> {
    let fade = raw.len() - len;
    let mut out = raw[..len].to_vec();
    for i in 0..fade {
        let x = i as f32 / fade as f32;
        out[i] = raw[i] * (x * PI / 2.0).sin() + raw[len + i] * (x * PI / 2.0).cos();
    }
    out
}

fn looping(ctx: &AudioContext, buffer: &AudioBuffer) -> Result<AudioBufferSourceNode, JsValue> {
    let src = ctx.create_buffer_source()?;
    src.set_buffer(Some(buffer));
    src.set_loop(true);
    Ok(src)
}

/// A looping control signal for shaping loudness at audio rate: it wanders about 1 by
/// roughly `depth` either way, never near silence, with its movement between `lo` and
/// `hi` Hz.
fn turbulence(
    ctx: &AudioContext,
    rng: &mut Rng,
    seconds: f32,
    lo: f32,
    hi: f32,
    depth: f32,
) -> Result<AudioBufferSourceNode, JsValue> {
    // Plenty for a signal this slow, and the lowest rate every browser accepts.
    const RATE: f32 = 8000.0;
    let len = (seconds * RATE) as usize;
    let fade = (2.0 * RATE) as usize;
    let warm = (1.5 / lo * RATE) as usize;  // let the filters settle before keeping anything
    let a_hi = 1.0 - (-2.0 * std::f64::consts::PI * (hi / RATE) as f64).exp();
    let a_lo = 1.0 - (-2.0 * std::f64::consts::PI * (lo / RATE) as f64).exp();
    let (mut l1, mut l2, mut mean) = (0.0f64, 0.0f64, 0.0f64);
    let mut raw = Vec::with_capacity(len + fade);
    for i in 0..warm + len + fade {
        l1 += a_hi * (rng.range(-1.0, 1.0) as f64 - l1);
        l2 += a_hi * (l1 - l2);
        mean += a_lo * (l2 - mean);
        if i >= warm {
            raw.push((l2 - mean) as f32);
        }
    }
    let rms = (raw.iter().map(|x| x * x).sum::<f32>() / raw.len() as f32).sqrt().max(1e-12);
    let mut out = seamless(&raw, len);
    for s in out.iter_mut() {
        *s = (1.0 + depth * *s / rms).clamp(0.2, 1.9);
    }
    let buffer = ctx.create_buffer(1, len as u32, RATE)?;
    buffer.copy_to_channel(&out, 0)?;
    looping(ctx, &buffer)
}

fn noise(rng: &mut Rng, n: usize, colour: &Colour) -> Vec<f32> {
    let mut out = Vec::with_capacity(n);
    match colour {
        Colour::Brown => {
            let mut b = 0.0f32;
            for _ in 0..n {
                b = (b + 0.02 * rng.range(-1.0, 1.0)) / 1.02;
                out.push(b);
            }
        }
        Colour::Pink => {
            // Paul Kellet's economy pink filter.
            let (mut b0, mut b1, mut b2) = (0.0f32, 0.0f32, 0.0f32);
            for _ in 0..n {
                let w = rng.range(-1.0, 1.0);
                b0 = 0.99765 * b0 + w * 0.0990460;
                b1 = 0.96300 * b1 + w * 0.2965164;
                b2 = 0.57000 * b2 + w * 1.0526913;
                out.push(b0 + b1 + b2 + w * 0.1848);
            }
        }
    }
    normalise(&mut out, 0.9);
    out
}

/// A loop of dense, tiny crackles: thousands of them, mostly faint, scattered across the
/// stereo field. Heard together they are the seethe of a big fire, which smooth noise
/// alone never is.
fn grain_loop(ctx: &AudioContext, rng: &mut Rng, seconds: f32) -> Result<AudioBufferSourceNode, JsValue> {
    const PER_SECOND: f32 = 300.0;
    let sr = ctx.sample_rate();
    let len = (seconds * sr) as usize;
    let mut left = vec![0.0f32; len];
    let mut right = vec![0.0f32; len];
    for _ in 0..(seconds * PER_SECOND) as usize {
        let start = rng.index(len);
        let decay = rng.range(0.00015, 0.0022) * sr;
        let amp = rng.f32().powi(3);  // mostly faint, now and then sharp
        let smooth = rng.range(0.3, 1.0);
        let angle = rng.range(0.0, PI / 2.0);
        let (gl, gr) = (angle.cos() * amp, angle.sin() * amp);
        let fall = (-1.0 / decay).exp();
        let (mut lp, mut env) = (0.0f32, 1.0f32);
        for k in 0..(decay * 7.0) as usize {
            lp += smooth * (rng.range(-1.0, 1.0) - lp);
            let v = lp * env;
            env *= fall;
            let i = (start + k) % len;  // wrapping past the end keeps the loop seamless
            left[i] += v * gl;
            right[i] += v * gr;
        }
    }
    // Level it by its average, not its loudest tick, so that the seethe comes out the same
    // strength whatever the dice did; then round off the few ticks that stick out too far.
    let power = left.iter().chain(&right).map(|s| s * s).sum::<f32>() / (2 * len) as f32;
    let k = 0.1 / power.sqrt().max(1e-9);
    left.iter_mut().chain(right.iter_mut()).for_each(|s| *s = 0.7 * (*s * k / 0.7).tanh());
    let buffer = ctx.create_buffer(2, len as u32, sr)?;
    buffer.copy_to_channel(&left, 0)?;
    buffer.copy_to_channel(&right, 1)?;
    looping(ctx, &buffer)
}

/// One crackle: a cluster of tiny decaying noise bursts, or, for `pop`, a
/// softer thump with a body to it, like a pocket of sap bursting.
fn crackle(ctx: &AudioContext, rng: &mut Rng, pop: bool) -> Result<AudioBuffer, JsValue> {
    let sr = ctx.sample_rate();
    let n = (rng.range(0.02, 0.09) * sr) as usize;
    let mut data = vec![0.0f32; n];
    let bursts = 1 + rng.index(4);
    for _ in 0..bursts {
        let start = rng.index(n * 6 / 10);
        let decay = rng.range(0.0012, 0.007) * sr;
        let amp = rng.range(0.3, 1.0);
        let smooth = rng.range(0.15, 0.9);
        let fall = (-1.0 / decay).exp();
        let (mut lp, mut env) = (0.0f32, 1.0f32);
        for s in data[start..].iter_mut() {
            if env < 1e-4 {
                break;
            }
            lp += smooth * (rng.range(-1.0, 1.0) - lp);
            *s += lp * env * amp;
            env *= fall;
        }
    }
    if pop {
        let freq = rng.range(90.0, 170.0);
        for (k, s) in data.iter_mut().enumerate() {
            let t = k as f32 / sr;
            *s += (2.0 * PI * freq * t).sin() * (-t / 0.018).exp() * 0.7;
        }
    }
    // Remove DC so pops do not thump the speaker cone.
    let (mut prev_x, mut prev_y) = (0.0f32, 0.0f32);
    for s in data.iter_mut() {
        let y = *s - prev_x + 0.995 * prev_y;
        prev_x = *s;
        prev_y = y;
        *s = y;
    }
    normalise(&mut data, 1.0);
    let buffer = ctx.create_buffer(1, n as u32, sr)?;
    buffer.copy_to_channel(&data, 0)?;
    Ok(buffer)
}

/// One whump: a soft-edged thud of very low noise with a falling tone under it, like a
/// pocket of gas catching.
fn whump(ctx: &AudioContext, rng: &mut Rng) -> Result<AudioBuffer, JsValue> {
    let sr = ctx.sample_rate();
    let n = (1.4 * sr) as usize;
    let attack = rng.range(0.025, 0.07) * sr;
    let decay = rng.range(0.18, 0.42) * sr;
    let fall = (-1.0 / decay).exp();
    let mut tail = 1.0f32;
    let envelope: Vec<f32> = (0..n)
        .map(|k| {
            let t = k as f32;
            let body = if t < attack {
                0.5 - 0.5 * (PI * t / attack).cos()
            } else {
                tail *= fall;
                tail
            };
            // Fade the very end, so the tail never stops short.
            body * ((n - k) as f32 / (0.1 * sr)).min(1.0)
        })
        .collect();

    let a = 1.0 - (-2.0 * PI * rng.range(55.0, 110.0) / sr).exp();
    let (mut l1, mut l2) = (0.0f32, 0.0f32);
    let mut data: Vec<f32> = envelope
        .iter()
        .map(|env| {
            l1 += a * (rng.range(-1.0, 1.0) - l1);
            l2 += a * (l1 - l2);
            l2 * env
        })
        .collect();
    normalise(&mut data, 1.0);

    let from = rng.range(52.0, 75.0);
    let mut phase = 0.0f32;
    for (k, s) in data.iter_mut().enumerate() {
        let fall = 1.0 - 0.35 * (k as f32 / (0.5 * sr)).min(1.0);
        phase += 2.0 * PI * from * fall / sr;
        *s += phase.sin() * envelope[k] * 0.4;
    }
    normalise(&mut data, 1.0);
    let buffer = ctx.create_buffer(1, n as u32, sr)?;
    buffer.copy_to_channel(&data, 0)?;
    Ok(buffer)
}

fn normalise(data: &mut [f32], peak: f32) {
    let max = data.iter().fold(0.0f32, |m, s| m.max(s.abs()));
    if max > 0.0 {
        let k = peak / max;
        data.iter_mut().for_each(|s| *s *= k);
    }
}
