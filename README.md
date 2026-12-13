# The Eye

A virtual fireplace, except the fire is a close-up of the Eye of Sauron. Rust compiled to
WebAssembly, rendered with WebGL2, with a procedural soundscape. There are no image or audio
files: every flame and every crackle is generated.

Live at <https://funfetched.github.io/sauron/>. Every push to `main` rebuilds it
(`.github/workflows/pages.yml`).

## Run it

```sh
wasm-pack build --target web --release
python3 -m http.server 8000
```

Then open <http://localhost:8000>. It must be served over http(s), not opened as a file.

- **Click** (or `M`) toggles the sound: the roar of a forest fire, seething with crackles and snaps, a rolling rumble and deep whumps beneath, and a low drone.
- **Double-click** (or `F`) toggles fullscreen.
- **Move the pointer** and the Eye finds you. Leave it alone and it goes back to searching.
- **`C`** lets the Eye watch the room through the webcam: it looks at whatever moves. Movement after a few seconds of stillness is *noticed*: the slit snaps shut, the fire surges, and it whumps and booms. Movement that keeps going is only followed. When it stops, the Eye keeps watching the spot for five to eight seconds; stand still longer and it loses you. The choice is remembered, and the camera is released whenever the page is hidden. If the Eye looks the wrong way, **`X`** flips left and right (also remembered). The picture never leaves the page: ten times a second a 160×120 copy is compared with the last one, then dropped.

While the page is visible, it keeps the screen awake, as a fireplace should.

## How it is built

| File | What it does |
| --- | --- |
| `src/shaders/eye.frag` | The picture, all from noise: the slit and its glowing lip, a dark iris of radial fibres, a body of filament fire, jets streaming from both corners, haze and embers |
| `src/eye.rs` | Behaviour: searching sweeps, fixations, staring at you, tracking the pointer or movement, surges. No browser APIs, unit-tested |
| `src/motion.rs` | Finds movement in webcam frames: where it is, ignoring sensor noise and the room brightening and dimming in the firelight. No browser APIs, unit-tested |
| `src/camera.rs` | The webcam: asking for it, grabbing small frames, releasing it |
| `src/audio.rs` | WebAudio synthesis, balanced against recordings of real wildfires: a broad bright roar, a dense grain of tiny crackles, snaps and pops, a rumble that rolls and swells, whumps, a drone, a boom when it notices you |
| `src/render.rs` | WebGL2 setup: one fullscreen triangle |
| `src/lib.rs` | Frame loop, input, adaptive resolution, 60 fps cap, wake lock, WebGL context-loss recovery |

`cargo test` runs the behaviour and motion tests natively.

Browsers only offer the camera to pages served over https or from localhost.

The render scale adapts to keep the frame rate up on slower GPUs. For testing, URL parameters
pin things down: `?t=<seconds>` starts the clock later, `?q=<0.1-1>` fixes the render scale,
and `?seed=<n>` fixes the randomness.
