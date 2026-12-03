# Apex Garage: project plan

## Vision

A top-tier racing game that runs comfortably in any browser, built on a real vehicle-physics platform.
Players start with a standard car, then design their own cars and parts (with help from any AI tool they like),
upload them, and test them in Realistic, Fun or Sandbox mode. Long term the framework extends to all forms of
transport, and the goal is that someone discovers a novel design that brings real-world efficiency gains.

## Principles

- **Everything in the browser.** No install. Fast first load. Runs on mid-range laptops and phones, scales up on strong PCs.
- **Data-driven physics.** A vehicle is an assembly of components with real physical data. The engine simulates whatever is plugged in.
- **Generic vehicle model.** Cars first, but components (power sources, transmissions, wheels, aero surfaces, mass) are not car-specific.
- **Energy tracked from day one.** Every run records energy used and losses per component, so efficiency claims can be proven.
- **Trustworthy physics.** Realistic mode is checked against published real-world data. Every spec value records whether it is published, measured or estimated.
- **Bring your own AI.** The platform ships a downloadable part kit; players use any AI tool to work out the maths, then upload the result.
- **Tunable look.** A custom renderer exposes the visual style as live dials saved as presets.

## Technology

| Area | Choice |
| --- | --- |
| Simulation core | Rust, compiled to WebAssembly, run in a Web Worker |
| Renderer | Custom, in Rust on wgpu (WebGPU, WebGL2 fallback) |
| Art style | Pixel art: 3D world rendered at low resolution, upscaled with crisp pixels |
| Menus, garage UI | TypeScript |
| Multiplayer server (later) | The same Rust simulation core, run natively |

## Steps

### Step 1: Physics core and own renderer
- Vehicle spec format: components with physical data and provenance (published / measured / estimated). Done: see `docs/spec-format.md`.
- Standard car: Mazda MX-5 (ND) 2.0, from published specs. Done.
- Vehicle physics: tyres, engine and drivetrain, load transfer, suspension, aero, brakes. Done: see `docs/physics.md`.
- Energy ledger: fuel/energy in, losses per component, efficiency per km. Done: the books close within 0.15%.
- Validation against real data (0-60 mph, quarter mile, top speed). Done: see `docs/validation.md`.
- Modes: Realistic, Fun (assists, forgiving grip), Sandbox (tweak anything live). Done.
- Next physics upgrades: relaxation-length tyres (removes low-speed creep), suspension geometry, primary sources for the estimated MX-5 values.
- Custom pixel renderer with live style dials: pixel size, palette, dithering, outlines, lighting steps, sky and fog. Four presets. Done: see `docs/rendering.md`.
- Track format and one test track, used by both the physics (asphalt, kerbs, grass) and the renderer. Done.
- Done: browser integration. The game runs in a canvas with keyboard, gamepad and touch input, the physics in a Web Worker, the style-dial and telemetry panels, and lap results with the energy ledger. Hosted on Vercel (see `web/README.md`).

### Step 2: Garage and part upload
- Upload a part file; the platform validates it and flags impossible or broken values.
- The part appears in your parts section and can be fitted and driven immediately.
- Live telemetry: power, grip, downforce, energy, lap delta.

### Step 3: Part kit and track editor
- Downloadable kit: the spec format, worked examples, and instructions written for AI tools.
- Sandbox track editor.

### Step 4: Racing, online and sharing
- Real-time multiplayer races with a server that keeps cars in sync and prevents cheating.
- Leaderboards; sharing cars, parts and tracks.
- Fairness rules and car classes decided here.

## Open questions (decided later)
- What players bring when importing a part (3D model + numbers, or description only).
- Fairness rules for custom cars in online racing.
- Flat pixel art vs low-resolution 3D: leaning low-resolution 3D.
- Licensing for real car brands in the public release, or "inspired by" designs instead.

## Design mockups
- Art-style comparison, pixel in-game view and garage screen: https://claude.ai/artifact/MnhdAKh5BatVvdh2cBbiGy
