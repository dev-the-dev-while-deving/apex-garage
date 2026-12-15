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

## The five passes

0. **Shadow map (directional depth).** A `1024x1024` `Depth32Float` directional shadow pass with a texel-snapped
   orthographic frustum (`58 m` radius) following the camera, skipped in the garage showroom or when disabled.
1. **Scene, at low resolution.** The world is drawn at screen size divided by `pixel_size` (a 1280x720
   screen with 2-pixel pixels draws 640x360). Lighting combines directional PCF shadows (cool-indigo shadow
   tint against warm sunlight), hemisphere sky/ground bounce, stepped cel brightness (`light_steps`), stylized
   glossy clearcoat car paint and smoked reflective glass, liveries (stripes and racing numbers), dynamic
   headlight cones and rear brake-light asphalt bounce, wet-road reflections, ambient light and distance fog.
   The pass writes colour, surface normal and encoded view-space depth into an 8-bit G-buffer plus `Depth32Float`.
2. **Half-res emissive bloom.** Extracts bright lamps and sun glints at half low-resolution and runs a
   separable Gaussian blur pass.
3. **Pixel pass, still at low resolution.** Sky dome with drifting procedural pixel clouds, solar halo, and
   night stars/moon (or studio showroom backdrop). Dark-indigo ink outlines from view-space depth jumps and
   normal creases, fading smoothly into fog. Additive bloom composite. Optional cinema film look (`Film`:
   lift/gain colour grade, sun lens flare, depth of field and camera motion blur, skipped at zero cost when
   off). Saturation and contrast. Finally, every pixel snaps to the palette via a `32^3` perceptual OKLab
   palette LUT with ordered (Bayer) dithering.
4. **Upscale.** Nearest-pixel scaling to the screen, so every game pixel is a crisp square.

Each mesh is drawn once per frame with all its copies instanced, so the whole test track with the car, 260
trees and the stands is a handful of draw calls. Only features that also exist in WebGL2 are used: no compute
shaders, no storage buffers, 8-bit colour targets and `Depth32Float`.

## Road material

The endless road's running surface is its own mesh per chunk, drawn with draw-item alpha `7.0`
(`endless::ROAD_MATERIAL`). Its vertex colours carry data, not colour: the road's direction in red and green and
`(kind + 0.98 * across) / 6` in blue. `road_surface` in `scene.wgsl` paints it per pixel at true size: asphalt
with aggregate, worn wheel tracks and tar-sealed cracks, darker highway, crumbling lanes, gravel, and 18 x 12 cm
setts that fade to their average colour where a pixel covers more than one stone. Lines, studs and kerbs stay
ordinary matte quads on top.

## Style dials

| Dial | What it does |
|---|---|
| `pixel_size` | Size of one game pixel in screen pixels, 1 to 16. |
| `palette` | Colours every pixel snaps to, as `#rrggbb`, up to 64 (baked into the `32^3` OKLab LUT). Empty means full colour. |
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

- **arcade**: the default game look. 64 colours, `pixel_size: 2`, light dithering (`0.2`), 5 light steps, crisp outlines.
- **handheld**: four shades of green, `pixel_size: 4`, heavy dithering (`0.6`), strong outlines.
- **sunset**: 32 warm-to-indigo colours, `pixel_size: 2`, low golden sun (`9°`).
- **clean**: no palette (full colour), `pixel_size: 1`, smooth lighting (`light_steps: 0`), subtle outlines.

## Sample frames

```sh
cargo run --release -p apex-render --example test_lap -- target/test-lap
```

The physics engine drives the MX-5 round `tracks/test-loop.json` (a robot driver steering along the
centreline), and the renderer draws it in every preset. It writes stills for each preset and a clip of the
lap (`lap.gif`). On a machine without a GPU, a software Vulkan driver (Mesa's lavapipe) works.

## The car & effects

Stock road cars (MX-5, GTI hot hatch, RX-8 rotary, Cayman GT4 flat-six, AMG GT V8, LFA V10) use dedicated
per-car body meshes (`crates/render/src/bodies.rs`, exported binary `assets/*.mesh`) split into painted
bodywork, trim/glass, head/accent lamps and dynamic tail/brake lamps, with per-car rim styles and opening
engine bays (`engines.rs`) for the garage showroom. Other vehicles and custom builds fall back to `BodyStyle`
lofted profiles (including open-wheel Formula bodies with staggered front/rear tyres), scaled to the spec's
length, width, height and wheelbase. `car_items` adds fitted aero/exhaust parts and poses the body and all four
wheels from physics (squat, dive, roll, aero ride-height, suspension travel, spin and steering).

A `CarLook` with `ghost: true` draws the car as a checkerboard dither (the scene shader discards every other
pixel), which reads as see-through in the pixel style without blending. The game uses it for the best-lap ghost.

In `apex-web` (`crates/web/src/particles.rs`), driving also emits tyre smoke, off-road dust, wet spray and
rain streaks, and records persistent ring-buffered tyre skid marks and gravel/grass ruts on the surface.

`cargo run --release -p apex-render --example car_shots -- <out-dir>` renders the car from the front, side, rear
and three-quarter view, plus a ghost next to a solid car.

## Not yet

- Cascaded shadow maps for very distant hills (the single `1024x1024` shadow map covers a `58 m` radius around the camera).
- Planar or screen-space reflections beyond wet-asphalt sheen and stylized clearcoat highlights.
- Custom user-uploaded 3D car meshes (custom vehicles currently select a `BodyStyle` profile).
- Browser integration is done: see `web/README.md`.
