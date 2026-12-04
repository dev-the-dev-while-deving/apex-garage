# Renderer

`crates/render` (`apex-render`) is the game's own renderer, written in Rust on wgpu. It runs on WebGPU in
the browser, falls back to WebGL2 where WebGPU is missing, and runs natively (Vulkan, Metal, DX12) for tools
and tests. The look is pixel art made from a real 3D world: the scene is drawn at low resolution, finished
with a pixel pass, and blown up to the screen with square pixels.

Every visual choice is a dial. Presets are saved sets of dials, stored as small JSON files.

## Using it

```rust
use apex_render::{Renderer, Scene, StyleDials, Camera, CarMeshes, car_items, track_mesh, scenery_items};

let mut r = Renderer::new(&device, surface_format);
let track_id = r.add_mesh(&device, &track_mesh(&track));          // static meshes are uploaded once
let style = StyleDials::preset("arcade").unwrap();                 // or StyleDials::from_json(saved)
let car = CarMeshes::new(&mut r, &device, &dims);                  // body and trim shaped for this car

// Every frame:
let mut items = vec![/* track, scenery */];
items.extend(car_items(&dims, &pose_from_physics, &look, &car));
let info = r.render(&device, &queue, &target_view, width, height, &Scene { camera, items }, &style);
```

`headless::Headless` renders without a window and returns RGBA bytes. Tests and the sample-frame tool use it.

## The three passes

1. **Scene, at low resolution.** The world is drawn at screen size divided by `pixel_size` (a 1280x720
   screen with 4-pixel pixels draws 320x180). Lighting is a sun with stepped brightness (`light_steps`),
   ambient light and distance fog. The pass writes colour, the surface normal and linear depth.
2. **Pixel pass, still at low resolution.** Sky gradient and sun disc where nothing was drawn. Outlines on
   silhouettes (where depth jumps) and creases (where the surface normal turns sharply); outlines fade into
   the fog. Saturation and contrast. Then every pixel snaps to the palette, with ordered (Bayer) dithering
   between neighbouring palette colours.
3. **Upscale.** Nearest-pixel scaling to the screen, so every game pixel is a crisp square.

Each mesh is drawn once per frame with all its copies instanced, so the whole test track with the car, 260
trees and the stands is 6 draw calls. Only features that also exist in WebGL2 are used: no compute shaders,
no storage buffers, 8-bit render targets.

## Style dials

| Dial | What it does |
|---|---|
| `pixel_size` | Size of one game pixel in screen pixels, 1 to 16. |
| `palette` | Colours every pixel snaps to, as `#rrggbb`, up to 64. Empty means full colour. |
| `dither`, `dither_size` | Strength (0 to 1) and pattern size (4 or 8) of the dithering between palette colours. |
| `outline`, `outline_strength` | Outline thickness (0 to 2 game pixels) and darkness. |
| `light_steps`, `ambient` | Brightness steps on lit surfaces (0 is smooth) and light on the shadow side. |
| `sun_elevation_deg`, `sun_azimuth_deg`, `sun_color` | Where the sun is and its colour. |
| `sky_top`, `sky_horizon`, `fog_density` | Sky gradient and distance fog (fog takes the horizon colour). |
| `saturation`, `contrast` | Colour grade before the palette. |
| `fov_deg` | Camera field of view. |

Dials missing from a preset file take plain defaults, and `StyleDials::sanitized` clamps every dial to the
range the renderer supports, so a hand-edited or player-made preset can't break a frame.

## Presets

In `crates/render/presets/`:

- **arcade**: the default game look. 35 colours, 4-pixel pixels, light dithering, outlines.
- **handheld**: four shades of green, 5-pixel pixels, heavy dithering.
- **sunset**: 16 warm colours and a low sun.
- **clean**: no palette, 3-pixel pixels, smooth light. Closest to the raw 3D render.

## Sample frames

```sh
cargo run --release -p apex-render --example test_lap -- target/test-lap
```

The physics engine drives the MX-5 round `tracks/test-loop.json` (a robot driver steering along the
centreline), and the renderer draws it in every preset. It writes stills for each preset and a clip of the
lap (`lap.gif`). On a machine without a GPU, a software Vulkan driver (Mesa's lavapipe) works.

## The car

`CarMeshes::new` lofts the body from cross-sections taken along the real MX-5's side and plan profile (low pointed
nose, wings rising over the wheels, long bonnet, short cockpit, rear haunches, short tail), scaled to the spec's
length, width, height and wheelbase, with round arches cut over each axle. A second mesh holds the trim:
windscreen, soft top, rear window, grille and floor. `car_items` adds lamps, diffuser, tailpipes and the four
wheels, and poses it all from the physics: body position and rotation (so squat, dive, roll and aero ride-height
changes show), each wheel's suspension travel, spin and steering angle.

A `CarLook` with `ghost: true` draws the car as a checkerboard dither (the scene shader discards every other
pixel), which reads as see-through in the pixel style without blending. The game uses it for the best-lap ghost.

`cargo run --release -p apex-render --example car_shots -- <out-dir>` renders the car from the front, side, rear
and three-quarter view, plus a ghost next to a solid car.

## Not yet

- Real shadows (cars and trees have a ground blob).
- Per-car body shapes: every car uses the MX-5 profile, scaled to its dimensions. A body-shape field in the spec
  would let each car carry its own profile.
- Effects: tyre smoke, skid marks, motion lines, rain.
- Surface and texture detail on the track.
- Browser integration is done: see `web/README.md`.
