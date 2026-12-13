# The Eye

A virtual fireplace, except the fire is a close-up of the Eye of Sauron. Rust compiled to
WebAssembly, rendered with WebGL2, with a procedural soundscape. There are no image or audio
files: every flame and every crackle is generated.

## Run it

```sh
wasm-pack build --target web --release
python3 -m http.server 8000
```

Then open <http://localhost:8000>. It must be served over http(s), not opened as a file.

- **Click** (or `M`) toggles the sound: the roar of a forest fire, seething with crackles and snaps, a rolling rumble and deep whumps beneath, and a low drone.
- **Double-click** (or `F`) toggles fullscreen.
- **Move the pointer** and the Eye finds you. Leave it alone and it goes back to searching.

While the page is visible, it keeps the screen awake, as a fireplace should.

## How it is built

| File | What it does |
| --- | --- |
| `src/shaders/eye.frag` | The picture, all from noise: the slit and its glowing lip, a dark iris of radial fibres, a body of filament fire, jets streaming from both corners, haze and embers |
| `src/eye.rs` | Behaviour: searching sweeps, fixations, staring at you, tracking the pointer, surges. No browser APIs, unit-tested |
| `src/audio.rs` | WebAudio synthesis, balanced against recordings of real wildfires: a broad bright roar, a dense grain of tiny crackles, snaps and pops, a rumble that rolls and swells, whumps, a drone, a boom when it notices you |
| `src/render.rs` | WebGL2 setup: one fullscreen triangle |
| `src/lib.rs` | Frame loop, input, adaptive resolution, 60 fps cap, wake lock, WebGL context-loss recovery |

`cargo test` runs the behaviour tests natively.

The render scale adapts to keep the frame rate up on slower GPUs. For testing, URL parameters
pin things down: `?t=<seconds>` starts the clock later, `?q=<0.1-1>` fixes the render scale,
and `?seed=<n>` fixes the randomness.
