//! The Eye of Sauron as a virtual fireplace.
//!
//! Rust drives everything: the eye's behaviour, the frame loop, input, the
//! procedural soundscape, watching the room through the webcam, adaptive
//! resolution and the screen wake lock. The picture itself is a single
//! fragment shader (`shaders/eye.frag`).
//!
//! URL parameters, mostly for testing: `?t=<seconds>` starts the fire's clock
//! later, `?q=<0.1..1>` pins the render scale, `?seed=<n>` fixes the RNG.

use std::cell::RefCell;
use std::rc::Rc;

use wasm_bindgen::JsCast;
use wasm_bindgen::prelude::*;
use web_sys::{
    Document, Event, EventTarget, HtmlCanvasElement, HtmlElement, KeyboardEvent, MouseEvent, Window,
};

mod audio;
mod camera;
pub mod eye;
pub mod motion;
mod render;
pub mod rng;

use camera::{Camera, Status as CameraStatus};
use eye::{Eye, Sighting, V2};
use render::{Renderer, Uniforms};
use rng::Rng;

/// How far the slit may travel from the centre, in eye units (screen heights).
/// The x reach must match GAZE_X in shaders/eye.frag.
const GAZE_REACH: V2 = V2 { x: 0.15, y: 0.055 };
/// Gaze asked for by the pointer at the edge of the screen; past 1 is clamped,
/// so the eye looks fully aside a little before the pointer reaches the edge.
const POINTER_REACH: V2 = V2 { x: 1.1, y: 1.25 };
/// Gaze asked for by movement at the edge of the camera's picture. People
/// rarely move right at the edge, so this reaches further.
const MOTION_REACH: V2 = V2 { x: 1.3, y: 1.2 };
/// Remembers whether the camera was on, so it comes back on the next visit.
const CAMERA_KEY: &str = "sauron.camera";
/// Remembers whether the camera's left and right are flipped.
const FLIP_KEY: &str = "sauron.flip";
/// Half-width of the fire's body in eye units; its jets run on past this.
/// Narrower screens shrink the eye until the body fits.
const BODY_HALF_WIDTH: f32 = 0.56;
/// The shader clock wraps here so that f32 time keeps sub-millisecond precision
/// over a long evening. A surge of fire covers the jump.
const TIME_WRAP_S: f64 = 8192.0;
/// How long the eye stays interested in a pointer that has stopped moving.
const POINTER_INTEREST_MS: f64 = 3500.0;
const HINT_MS: f64 = 4500.0;
const CURSOR_HIDE_MS: f64 = 2500.0;
/// Fire is soft: past ~1080p more pixels only cost power.
const MAX_PIXELS: f64 = 2_400_000.0;
const MIN_QUALITY: f64 = 0.35;
const MIN_FRAME_MS: f64 = 12.0;

#[wasm_bindgen(start)]
pub fn start() -> Result<(), JsValue> {
    std::panic::set_hook(Box::new(|info| web_sys::console::error_1(&info.to_string().into())));

    let window = web_sys::window().ok_or("no window")?;
    let document = window.document().ok_or("no document")?;
    let canvas: HtmlCanvasElement = document
        .get_element_by_id("eye")
        .ok_or("missing <canvas id=\"eye\">")?
        .dyn_into()?;
    let hint = document.get_element_by_id("hint").and_then(|e| e.dyn_into::<HtmlElement>().ok());
    let params = Params::read(&window);

    let renderer = match Renderer::new(&canvas) {
        Ok(r) => r,
        Err(e) => {
            web_sys::console::error_1(&e.into());
            if let Some(h) = &hint {
                h.set_text_content(Some("The Eye needs WebGL2, which this browser could not provide."));
            }
            return Ok(());
        }
    };

    let seed = params.seed.unwrap_or_else(|| (js_sys::Math::random() * 9.007e15) as u64);
    let mut rng = Rng::new(seed);
    let eye = Eye::new(&mut rng);
    let now = now(&window);
    let camera = Camera::new(&document)
        .inspect_err(|e| web_sys::console::warn_2(&"no camera support:".into(), e))
        .ok();
    let camera_wanted = camera.is_some() && stored(&window, CAMERA_KEY).as_deref() == Some("on");
    let camera_flipped = stored(&window, FLIP_KEY).as_deref() == Some("on");
    let mut app = App {
        window: window.clone(),
        document: document.clone(),
        canvas: canvas.clone(),
        hint,
        renderer: Some(renderer),
        eye,
        rng,
        sound: None,
        camera,
        camera_wanted,
        camera_flipped,
        quality: Quality::new(params.quality),
        last_ts: None,
        shader_time: params.time.unwrap_or(0.0),
        pointer: None,
        pointer_client: (f64::NAN, f64::NAN),
        pointer_moved_at: f64::NEG_INFINITY,
        active_at: now,
        hint_shown: true,
        cursor_shown: true,
    };
    if app.camera_wanted && !document.hidden() {
        app.start_camera();
    }
    app.refresh_hint_text();
    let app = Rc::new(RefCell::new(app));

    install_handlers(&app, &window, &document, &canvas)?;
    request_wake_lock(&window);
    run_loop(app, window);
    Ok(())
}

struct App {
    window: Window,
    document: Document,
    canvas: HtmlCanvasElement,
    hint: Option<HtmlElement>,
    renderer: Option<Renderer>,
    eye: Eye,
    rng: Rng,
    sound: Option<audio::Soundscape>,
    camera: Option<Camera>,
    /// The camera should be on whenever the page is visible.
    camera_wanted: bool,
    /// Movement on the viewer's left makes the eye look right, and the other
    /// way round. Off by default: the eye looks towards whoever moved.
    camera_flipped: bool,
    quality: Quality,
    last_ts: Option<f64>,
    shader_time: f64,
    /// Latest pointer position, -1..1 across the screen, y up.
    pointer: Option<V2>,
    pointer_client: (f64, f64),
    pointer_moved_at: f64,
    active_at: f64,
    hint_shown: bool,
    cursor_shown: bool,
}

impl App {
    fn frame(&mut self, ts: f64) {
        let dt_ms = self.last_ts.map(|last| ts - last);
        // On 120/144 Hz displays, draw about every other refresh: fire gains
        // nothing above ~60 fps and a fireplace runs for hours.
        if dt_ms.is_some_and(|ms| ms < MIN_FRAME_MS) {
            return;
        }
        self.last_ts = Some(ts);
        if let Some(ms) = dt_ms {
            self.quality.observe(ms, ts);
        }
        // A hidden tab stops the loop; on return, carry on rather than leap.
        let dt = dt_ms.map_or(0.0, |ms| (ms / 1000.0).clamp(0.0, 0.1));

        self.shader_time += dt;
        if self.shader_time >= TIME_WRAP_S {
            self.shader_time -= TIME_WRAP_S;
            self.eye.kindle(1.0);
        }

        let motion = match &mut self.camera {
            Some(camera) => {
                if camera.poll(ts) {
                    self.on_camera_status(ts);
                }
                self.camera.as_mut().and_then(|c| c.sighting(ts, dt as f32))
            }
            None => None,
        };
        // The pointer, when someone is using it, outranks movement in the room.
        let pointer = self.pointer.filter(|_| ts - self.pointer_moved_at < POINTER_INTEREST_MS);
        let flip = if self.camera_flipped { -1.0 } else { 1.0 };
        let seen = pointer
            .map(|p| Sighting::pointer(V2::new(p.x * POINTER_REACH.x, p.y * POINTER_REACH.y)))
            .or_else(|| motion.map(|m| Sighting::motion(V2::new(flip * m.x * MOTION_REACH.x, m.y * MOTION_REACH.y))));
        let events = self.eye.update(dt as f32, seen, &mut self.rng);
        let look = self.eye.look();

        if let Some(sound) = &mut self.sound {
            sound.update(dt as f32, look.flare, events, &mut self.rng);
        }

        let (width, height, scale) = self.fit_canvas();
        if let Some(renderer) = &self.renderer {
            renderer.draw(&Uniforms {
                width,
                height,
                time: self.shader_time as f32,
                pupil: [look.gaze.x * GAZE_REACH.x, look.gaze.y * GAZE_REACH.y, look.pupil],
                flare: look.flare,
                scale,
            });
        }

        self.update_chrome(ts);
    }

    /// Sizes the backing store to the window and returns it with the eye's
    /// scale, which shrinks the eye to fit narrow (portrait) screens.
    fn fit_canvas(&mut self) -> (u32, u32, f32) {
        let (css_w, css_h) = self.viewport();
        let dpr = self.window.device_pixel_ratio().clamp(0.5, 2.0);
        let mut w = css_w * dpr * self.quality.level;
        let mut h = css_h * dpr * self.quality.level;
        if w * h > MAX_PIXELS {
            let k = (MAX_PIXELS / (w * h)).sqrt();
            w *= k;
            h *= k;
        }
        let (w, h) = (w.round().max(1.0) as u32, h.round().max(1.0) as u32);
        if self.canvas.width() != w {
            self.canvas.set_width(w);
        }
        if self.canvas.height() != h {
            self.canvas.set_height(h);
        }
        let aspect = (css_w / css_h) as f32;
        (w, h, (aspect * 0.5 / BODY_HALF_WIDTH).min(1.0))
    }

    fn viewport(&self) -> (f64, f64) {
        let dim = |v: Result<JsValue, JsValue>| v.ok().and_then(|v| v.as_f64()).unwrap_or(1.0).max(1.0);
        (dim(self.window.inner_width()), dim(self.window.inner_height()))
    }

    /// Fades the hint and hides the cursor once nobody is fiddling.
    fn update_chrome(&mut self, now: f64) {
        let idle = now - self.active_at;
        let hint = idle < HINT_MS;
        if hint != self.hint_shown {
            self.hint_shown = hint;
            if let Some(h) = &self.hint {
                let _ = h.class_list().toggle_with_force("hidden", !hint);
            }
        }
        let cursor = idle < CURSOR_HIDE_MS;
        if cursor != self.cursor_shown {
            self.cursor_shown = cursor;
            let _ = self.canvas.style().set_property("cursor", if cursor { "default" } else { "none" });
        }
    }

    fn refresh_hint_text(&self) {
        let sound = match &self.sound {
            Some(s) if !s.muted() => "click to mute",
            _ => "click for sound",
        };
        let camera = match self.camera.as_ref().map(Camera::status) {
            None => None,
            Some(CameraStatus::Off) => Some("C for camera"),
            Some(CameraStatus::Starting) => Some("opening the camera…"),
            Some(CameraStatus::On) => Some("C to close camera"),
            Some(CameraStatus::Failed(why)) => Some(*why),
        };
        let flip = match self.camera.as_ref().map(Camera::status) {
            Some(CameraStatus::On) if self.camera_flipped => Some("X to unflip left/right"),
            Some(CameraStatus::On) => Some("X to flip left/right"),
            _ => None,
        };
        // On a narrow screen the hint wraps, but only between its parts.
        let text = [Some(sound), camera, flip, Some("F for fullscreen")]
            .into_iter()
            .flatten()
            .map(|part| part.replace(' ', "\u{a0}"))
            .collect::<Vec<_>>()
            .join("\u{a0}\u{a0}·  ");
        if let Some(h) = &self.hint {
            h.set_text_content(Some(&text));
        }
    }

    fn toggle_camera(&mut self) {
        if self.camera.is_none() {
            return;
        }
        self.camera_wanted = !self.camera_wanted;
        store(&self.window, CAMERA_KEY, if self.camera_wanted { "on" } else { "off" });
        if self.camera_wanted {
            self.start_camera();
        } else if let Some(c) = &mut self.camera {
            c.stop();
        }
        self.refresh_hint_text();
        self.active_at = now(&self.window);
    }

    fn toggle_flip(&mut self) {
        if self.camera.is_none() {
            return;
        }
        self.camera_flipped = !self.camera_flipped;
        store(&self.window, FLIP_KEY, if self.camera_flipped { "on" } else { "off" });
        self.refresh_hint_text();
        self.active_at = now(&self.window);
    }

    fn start_camera(&mut self) {
        if let Some(c) = &mut self.camera {
            c.start(&self.window);
            if matches!(c.status(), CameraStatus::Failed(_)) {
                self.camera_failed();
            }
        }
    }

    fn on_camera_status(&mut self, now: f64) {
        if self.camera.as_ref().is_some_and(|c| matches!(c.status(), CameraStatus::Failed(_))) {
            self.camera_failed();
        }
        self.refresh_hint_text();
        self.active_at = now;
    }

    /// Shows why, and stops asking: pressing C tries again.
    fn camera_failed(&mut self) {
        if let Some(c) = &self.camera
            && let CameraStatus::Failed(why) = c.status()
        {
            web_sys::console::warn_1(&format!("camera: {why}").into());
        }
        self.camera_wanted = false;
        store(&self.window, CAMERA_KEY, "off");
        self.active_at = now(&self.window);
    }

    fn on_pointer_move(&mut self, e: &MouseEvent) {
        let client = (e.client_x() as f64, e.client_y() as f64);
        // Browsers send synthetic moves (e.g. when the cursor is hidden);
        // only real movement counts.
        if client == self.pointer_client {
            return;
        }
        self.pointer_client = client;
        let (w, h) = self.viewport();
        self.pointer = Some(V2::new(
            (client.0 / w * 2.0 - 1.0) as f32,
            (1.0 - client.1 / h * 2.0) as f32,
        ));
        let now = now(&self.window);
        self.pointer_moved_at = now;
        self.active_at = now;
    }

    fn toggle_sound(&mut self) {
        match &mut self.sound {
            Some(s) => {
                let muted = !s.muted();
                s.set_muted(muted);
            }
            None => match audio::Soundscape::new(&mut self.rng) {
                Ok(s) => self.sound = Some(s),
                Err(e) => web_sys::console::warn_2(&"could not start audio:".into(), &e),
            },
        }
        self.refresh_hint_text();
        self.active_at = now(&self.window);
    }

    fn toggle_fullscreen(&self) {
        if self.document.fullscreen_element().is_some() {
            self.document.exit_fullscreen();
        } else if let Some(root) = self.document.document_element() {
            let _ = root.request_fullscreen();
        }
    }

    fn on_visibility(&mut self) {
        let hidden = self.document.hidden();
        if let Some(s) = &self.sound {
            s.set_suspended(hidden);
        }
        // Nobody is looking at the eye, so it stops looking back, and the
        // camera's light goes off.
        if hidden {
            if let Some(c) = &mut self.camera {
                c.stop();
            }
        } else if self.camera_wanted {
            self.start_camera();
            self.refresh_hint_text();
        }
        if !hidden {
            // The wake lock is released whenever the page is hidden.
            request_wake_lock(&self.window);
        }
    }
}

/// Adapts the render scale to keep the frame rate up, with hysteresis so it
/// does not oscillate.
struct Quality {
    level: f64,
    fixed: bool,
    cap: f64,
    avg_ms: f64,
    slow_ms: f64,
    fast_ms: f64,
    raised_at: f64,
}

impl Quality {
    fn new(fixed: Option<f64>) -> Self {
        Quality {
            level: fixed.unwrap_or(1.0).clamp(0.1, 1.0),
            fixed: fixed.is_some(),
            cap: 1.0,
            avg_ms: 16.7,
            slow_ms: 0.0,
            fast_ms: 0.0,
            raised_at: f64::NEG_INFINITY,
        }
    }

    fn observe(&mut self, dt_ms: f64, now: f64) {
        if self.fixed || !(dt_ms > 0.0) || dt_ms > 250.0 {
            return;
        }
        self.avg_ms += (dt_ms - self.avg_ms) * 0.05;
        if self.avg_ms > 21.0 {
            self.slow_ms += dt_ms;
            self.fast_ms = 0.0;
        } else {
            self.slow_ms = 0.0;
            self.fast_ms = if self.avg_ms < 17.8 { self.fast_ms + dt_ms } else { 0.0 };
        }
        if self.slow_ms > 1500.0 && self.level > MIN_QUALITY {
            if now - self.raised_at < 12_000.0 {
                // The last step up was one too many; do not try it again.
                self.cap = self.level * 0.95;
            }
            self.level = (self.level * 0.85).max(MIN_QUALITY);
            self.slow_ms = 0.0;
            self.avg_ms = 16.7;
        } else if self.fast_ms > 10_000.0 && self.level < self.cap {
            self.level = (self.level * 1.1).min(self.cap);
            self.fast_ms = 0.0;
            self.raised_at = now;
        }
    }
}

#[derive(Default)]
struct Params {
    time: Option<f64>,
    quality: Option<f64>,
    seed: Option<u64>,
}

impl Params {
    fn read(window: &Window) -> Self {
        let mut p = Params::default();
        let search = window.location().search().unwrap_or_default();
        for pair in search.trim_start_matches('?').split('&') {
            let (key, value) = pair.split_once('=').unwrap_or((pair, ""));
            match key {
                "t" => p.time = value.parse().ok(),
                "q" => p.quality = value.parse().ok(),
                "seed" => p.seed = value.parse().ok(),
                _ => {}
            }
        }
        p
    }
}

fn now(window: &Window) -> f64 {
    window.performance().map_or(0.0, |p| p.now())
}

fn stored(window: &Window, key: &str) -> Option<String> {
    window.local_storage().ok().flatten()?.get_item(key).ok().flatten()
}

/// Remembering is a nicety: private browsing may refuse it.
fn store(window: &Window, key: &str, value: &str) {
    if let Ok(Some(storage)) = window.local_storage() {
        let _ = storage.set_item(key, value);
    }
}

fn install_handlers(
    app: &Rc<RefCell<App>>,
    window: &Window,
    document: &Document,
    canvas: &HtmlCanvasElement,
) -> Result<(), JsValue> {
    listen(window, "pointermove", app, |app, e: MouseEvent| app.on_pointer_move(&e))?;
    listen(window, "pointerdown", app, |app, e: MouseEvent| app.on_pointer_move(&e))?;
    // `click` rather than `pointerdown`: on touch screens only the former may
    // start audio. A double-click toggles twice, so it leaves sound as it was.
    listen(window, "click", app, |app, _: MouseEvent| app.toggle_sound())?;
    listen(window, "dblclick", app, |app, _: MouseEvent| app.toggle_fullscreen())?;
    listen(window, "keydown", app, |app, e: KeyboardEvent| {
        if e.ctrl_key() || e.meta_key() || e.alt_key() || e.repeat() {
            return;
        }
        match e.key().as_str() {
            "f" | "F" => app.toggle_fullscreen(),
            "c" | "C" => app.toggle_camera(),
            "x" | "X" => app.toggle_flip(),
            "m" | "M" | " " => {
                e.prevent_default();
                app.toggle_sound();
            }
            _ => {}
        }
        app.active_at = now(&app.window);
    })?;
    listen(document, "mouseout", app, |app, e: MouseEvent| {
        // Leaving the window: the eye loses track of you.
        if e.related_target().is_none() {
            app.pointer = None;
        }
    })?;
    listen(document, "visibilitychange", app, |app, _: Event| app.on_visibility())?;
    listen(canvas, "webglcontextlost", app, |app, e: Event| {
        e.prevent_default();
        app.renderer = None;
    })?;
    listen(canvas, "webglcontextrestored", app, |app, _: Event| {
        app.renderer = match Renderer::new(&app.canvas) {
            Ok(r) => Some(r),
            Err(err) => {
                web_sys::console::error_1(&err.into());
                None
            }
        };
    })?;
    Ok(())
}

fn listen<E: JsCast + 'static>(
    target: &EventTarget,
    name: &str,
    app: &Rc<RefCell<App>>,
    mut handler: impl FnMut(&mut App, E) + 'static,
) -> Result<(), JsValue> {
    let app = app.clone();
    let callback = Closure::<dyn FnMut(Event)>::new(move |e: Event| {
        if let Ok(e) = e.dyn_into::<E>() {
            handler(&mut app.borrow_mut(), e);
        }
    });
    target.add_event_listener_with_callback(name, callback.as_ref().unchecked_ref())?;
    callback.forget();
    Ok(())
}

fn run_loop(app: Rc<RefCell<App>>, window: Window) {
    let slot: Rc<RefCell<Option<Closure<dyn FnMut(f64)>>>> = Rc::new(RefCell::new(None));
    let next = slot.clone();
    let win = window.clone();
    *slot.borrow_mut() = Some(Closure::new(move |ts: f64| {
        app.borrow_mut().frame(ts);
        if let Some(cb) = next.borrow().as_ref() {
            let _ = win.request_animation_frame(cb.as_ref().unchecked_ref());
        }
    }));
    if let Some(cb) = slot.borrow().as_ref() {
        let _ = window.request_animation_frame(cb.as_ref().unchecked_ref());
    }
}

/// Keeps the screen awake while the page is visible, as a fireplace should.
/// Done through reflection because web-sys gates the Wake Lock API behind
/// unstable flags.
fn request_wake_lock(window: &Window) {
    let Ok(lock) = js_sys::Reflect::get(&window.navigator(), &"wakeLock".into()) else {
        return;
    };
    if lock.is_undefined() || lock.is_null() {
        return;
    }
    let Ok(request) = js_sys::Reflect::get(&lock, &"request".into()) else {
        return;
    };
    let Ok(request) = request.dyn_into::<js_sys::Function>() else {
        return;
    };
    if let Ok(promise) = request.call1(&lock, &"screen".into())
        && let Ok(promise) = promise.dyn_into::<js_sys::Promise>()
    {
        // Refusal (battery saver, hidden page) is fine: it is a nicety.
        let ignore = Closure::<dyn FnMut(JsValue)>::new(|_| {});
        let _ = promise.catch(&ignore);
        ignore.forget();
    }
}
