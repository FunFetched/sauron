//! The webcam, for the eye to watch the room with.
//!
//! Nothing leaves the page: ten times a second a 160x120 copy of the picture
//! is drawn to a canvas, read back and handed to `motion.rs`, then dropped.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use wasm_bindgen::JsCast;
use wasm_bindgen::prelude::*;
use web_sys::{
    CanvasRenderingContext2d, Document, HtmlCanvasElement, HtmlVideoElement, MediaStream,
    MediaStreamConstraints, MediaStreamTrack, Window,
};

use crate::eye::V2;
use crate::motion::Watcher;

const GRAB_W: u32 = 160;
const GRAB_H: u32 = 120;
const GRAB_EVERY_MS: f64 = 100.0;
/// HTMLMediaElement.HAVE_CURRENT_DATA
const HAVE_CURRENT_DATA: u16 = 2;

#[derive(Clone, Debug, PartialEq)]
pub enum Status {
    Off,
    Starting,
    On,
    /// Could not start, or stopped working; says why, for the hint.
    Failed(&'static str),
}

type Arrival = Option<Result<MediaStream, &'static str>>;

pub struct Camera {
    video: HtmlVideoElement,
    ctx: CanvasRenderingContext2d,
    status: Status,
    stream: Option<MediaStream>,
    /// Where the request for the camera delivers its answer.
    arrived: Rc<RefCell<Arrival>>,
    /// Bumped by every start and stop, so that an answer to a request that
    /// was given up on releases the camera at once.
    request: Rc<Cell<u32>>,
    last_grab: f64,
    watcher: Watcher,
}

impl Camera {
    pub fn new(document: &Document) -> Result<Self, JsValue> {
        let video: HtmlVideoElement = document.create_element("video")?.dyn_into()?;
        video.set_muted(true);
        video.set_autoplay(true);
        video.set_attribute("playsinline", "")?;
        // In the page but invisible: some browsers will not decode a video
        // that is not in the document.
        video.set_attribute(
            "style",
            "position:fixed;left:0;top:0;width:1px;height:1px;opacity:0;pointer-events:none",
        )?;
        if let Some(body) = document.body() {
            body.append_child(&video)?;
        }

        let canvas: HtmlCanvasElement = document.create_element("canvas")?.dyn_into()?;
        canvas.set_width(GRAB_W);
        canvas.set_height(GRAB_H);
        let opts = js_sys::Object::new();
        js_sys::Reflect::set(&opts, &"willReadFrequently".into(), &true.into())?;
        let ctx: CanvasRenderingContext2d = canvas
            .get_context_with_context_options("2d", &opts)?
            .ok_or("no 2d canvas")?
            .dyn_into()?;

        Ok(Camera {
            video,
            ctx,
            status: Status::Off,
            stream: None,
            arrived: Rc::new(RefCell::new(None)),
            request: Rc::new(Cell::new(0)),
            last_grab: f64::NEG_INFINITY,
            watcher: Watcher::new(),
        })
    }

    pub fn status(&self) -> &Status {
        &self.status
    }

    /// Asks for the camera. The browser may ask the user first; the answer
    /// arrives later and `poll` picks it up.
    pub fn start(&mut self, window: &Window) {
        if matches!(self.status, Status::Starting | Status::On) {
            return;
        }
        let navigator = window.navigator();
        let has_devices = js_sys::Reflect::get(&navigator, &"mediaDevices".into())
            .is_ok_and(|d| !d.is_undefined() && !d.is_null());
        if !has_devices {
            // Browsers only offer cameras to secure pages.
            self.status = Status::Failed("the camera needs https or localhost");
            return;
        }
        let promise = navigator.media_devices().and_then(|devices| {
            let video = js_sys::Object::new();
            let ideal = |v: f64| {
                let o = js_sys::Object::new();
                let _ = js_sys::Reflect::set(&o, &"ideal".into(), &v.into());
                o
            };
            js_sys::Reflect::set(&video, &"width".into(), &ideal(320.0))?;
            js_sys::Reflect::set(&video, &"height".into(), &ideal(240.0))?;
            js_sys::Reflect::set(&video, &"frameRate".into(), &ideal(15.0))?;
            js_sys::Reflect::set(&video, &"facingMode".into(), &"user".into())?;
            let constraints = MediaStreamConstraints::new();
            constraints.set_video(&video);
            devices.get_user_media_with_constraints(&constraints)
        });
        let promise = match promise {
            Ok(p) => p,
            Err(_) => {
                self.status = Status::Failed("no camera");
                return;
            }
        };

        let id = self.request.get().wrapping_add(1);
        self.request.set(id);
        self.status = Status::Starting;
        let (slot, current) = (self.arrived.clone(), self.request.clone());
        let granted = Closure::<dyn FnMut(JsValue)>::new(move |v: JsValue| {
            let stream: MediaStream = v.unchecked_into();
            if current.get() == id {
                *slot.borrow_mut() = Some(Ok(stream));
            } else {
                stop_tracks(&stream);
            }
        });
        let (slot, current) = (self.arrived.clone(), self.request.clone());
        let refused = Closure::<dyn FnMut(JsValue)>::new(move |e: JsValue| {
            if current.get() == id {
                *slot.borrow_mut() = Some(Err(reason(&e)));
            }
        });
        let _ = promise.then2(&granted, &refused);
        granted.forget();
        refused.forget();
    }

    /// Releases the camera, turning its light off.
    pub fn stop(&mut self) {
        self.request.set(self.request.get().wrapping_add(1));
        if let Some(Ok(stream)) = self.arrived.borrow_mut().take() {
            stop_tracks(&stream);
        }
        if let Some(stream) = self.stream.take() {
            stop_tracks(&stream);
        }
        self.video.set_src_object(None);
        self.status = Status::Off;
        self.watcher.reset();
    }

    /// Call every animation frame. Picks up the camera when it arrives, and
    /// looks at it every so often. Returns true when the status changed.
    pub fn poll(&mut self, now_ms: f64) -> bool {
        let before = self.status.clone();
        let arrived = self.arrived.borrow_mut().take();
        match arrived {
            Some(Ok(stream)) => {
                self.video.set_src_object(Some(&stream));
                if let Ok(p) = self.video.play() {
                    let ignore = Closure::<dyn FnMut(JsValue)>::new(|_| {});
                    let _ = p.catch(&ignore);
                    ignore.forget();
                }
                self.stream = Some(stream);
                self.status = Status::On;
            }
            Some(Err(why)) => self.status = Status::Failed(why),
            None => {}
        }

        if self.status == Status::On && now_ms - self.last_grab >= GRAB_EVERY_MS {
            self.last_grab = now_ms;
            if self.stream.as_ref().is_some_and(|s| !s.active()) {
                self.stop();
                self.status = Status::Failed("the camera went away");
            } else if self.video.ready_state() >= HAVE_CURRENT_DATA {
                self.grab(now_ms);
            }
        }
        self.status != before
    }

    fn grab(&mut self, now_ms: f64) {
        let (w, h) = (GRAB_W as f64, GRAB_H as f64);
        if self.ctx.draw_image_with_html_video_element_and_dw_and_dh(&self.video, 0.0, 0.0, w, h).is_err() {
            return;
        }
        if let Ok(image) = self.ctx.get_image_data(0.0, 0.0, w, h) {
            self.watcher.frame(&image.data(), GRAB_W as usize, GRAB_H as usize, now_ms / 1000.0);
        }
    }

    /// Where something moved lately, in -1..1 across the picture, mirrored to
    /// match the viewer's left and right; `None` when nothing is moving.
    pub fn sighting(&mut self, now_ms: f64, dt: f32) -> Option<V2> {
        if self.status != Status::On {
            return None;
        }
        self.watcher.sighting(now_ms / 1000.0, dt)
    }
}

fn stop_tracks(stream: &MediaStream) {
    for track in stream.get_tracks().iter() {
        if let Ok(track) = track.dyn_into::<MediaStreamTrack>() {
            track.stop();
        }
    }
}

/// A short reason for the hint, from getUserMedia's error.
fn reason(e: &JsValue) -> &'static str {
    let name = js_sys::Reflect::get(e, &"name".into()).ok().and_then(|n| n.as_string()).unwrap_or_default();
    match name.as_str() {
        "NotAllowedError" | "SecurityError" => "the camera was not allowed",
        "NotFoundError" | "OverconstrainedError" => "no camera found",
        "NotReadableError" | "AbortError" => "the camera is in use elsewhere",
        _ => "the camera would not start",
    }
}
