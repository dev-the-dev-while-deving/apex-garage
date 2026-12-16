# Apex Garage: project plan

## Vision

A top-tier racing game that runs comfortably in any browser, built on a real vehicle-physics platform.
Players start with a standard car, then design their own cars and parts (with help from any AI tool they like),
upload them, and test them in Realistic, Fun or Sandbox mode. Long term the framework extends to all forms of
transport, and the goal is that someone discovers a novel design that brings real-world efficiency gains.

## Current scope (2026-12-11)

The game is stripped back to its core: **a midnight run in a car you engineered yourself.** The browser game now has
one mode, the endless road in the Night Run look, and one car, the F1 car, until the player's own designed car
replaces it. Career, daily and weekly events, drag strip, free roam, circuits and the track editor, replays and photo
mode, the garage, paint, the share hub, accounts and online racing were removed from the web app; they are in git
history (commit ebebdab is the last full game). The Rust crates, the online server, the part kit and all vehicle,
track and part files are unchanged: the physics tests and the dormant server still use them.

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
| Multiplayer server | The same Rust simulation core, compiled to WebAssembly, in Cloudflare Durable Objects |

## Steps

### Step 1: Physics core and own renderer
- Vehicle spec format: components with physical data and provenance (published / measured / estimated). Done: see `docs/spec-format.md`.
- Standard car: Mazda MX-5 (ND) 2.0, from published specs. Done.
- Vehicle physics: tyres, engine and drivetrain, load transfer, suspension, aero, brakes. Done: see `docs/physics.md`.
- Energy ledger: fuel/energy in, losses per component, efficiency per km. Done: the books close within 0.15%.
- Validation against real data (0-60 mph, quarter mile, top speed). Done: see `docs/validation.md`.
- Modes: Realistic, Fun (assists, forgiving grip), Sandbox (tweak anything live). Done.
- Done in v0.2: relaxation-length tyres (no more low-speed creep) and suspension geometry (roll centres, anti-dive and anti-squat, camber). Next: primary sources for the estimated MX-5 values.
- Custom pixel renderer with live style dials: pixel size, palette, dithering, outlines, lighting steps, sky and fog. Four presets. Done: see `docs/rendering.md`.
- Track format and one test track, used by both the physics (asphalt, kerbs, grass) and the renderer. Done.
- Done: browser integration. The game runs in a canvas with keyboard, gamepad and touch input, the physics in a Web Worker, the style-dial and telemetry panels, and lap results with the energy ledger. Live at https://apex-garage-five.vercel.app, hosted on Vercel (see `web/README.md`).

### Step 2: Garage and part upload
- Upload a part file; the platform validates it and flags impossible or broken values.
- The part appears in your parts section and can be fitted and driven immediately.
- Live telemetry: power, grip, downforce, energy, lap delta.

### Step 3: Part kit and track editor
- Downloadable kit: the spec format, worked examples, and instructions written for AI tools.
- Sandbox track editor. Done in v0.5.

### Step 4: Racing, online and sharing
- Real-time multiplayer races with a server that keeps cars in sync and prevents cheating.
- Leaderboards; sharing cars, parts and tracks.
- Fairness rules and car classes decided here.

## Future milestones

Release milestones on top of the live game. They fill in Steps 2 to 4 above, in this order.

- **v0.2 Feel and polish.** Done. Relaxation-length tyres (fixes creep on hills), suspension geometry (roll centres, anti-dive and anti-squat, camber), the MX-5's real body shape in pixel style, engine sound generated from each engine's layout and firing order with a swappable exhaust, and a ghost car of your best lap.
- **v0.3 Garage and parts.** Done. A garage screen to swap parts per slot, with eleven engine types (inline-3 to V12, flat-four and flat-six, cross- and flat-plane V8, twin-rotor rotary) and five exhausts built in; part upload through the same validator; and the robot driver's figures (power, mass, 0-100, quarter mile, braking, cornering, squat and dive) and your best lap compared before and after. Each build keeps its own ghost.
- **v0.4 Part kit.** Done. A downloadable kit (PART KIT in the garage) with the spec format, a JSON Schema and a table of every checked range (both generated from the validator), worked examples for every slot with the maths in their notes, the standard car, and instructions written for AI tools, so any AI can produce a valid part.
- **Bring your own AI, live.** The garage's DESIGN A PART WITH ANY AI card: say what you want, copy a prompt (the kit's instructions and ranges plus the car's own file) into any AI, paste its answer back. The checker reads the JSON out of the answer and checks it in three stages: format, physical limits (the validator), and a test drive where the robot driver runs the car with the part and the physics must still hold (energy closing, finite figures, nothing past grip). Default rules until fairness is decided: imported parts are part files only, work offline and in unrated online rooms, and stay off ratings, online leaderboards and the hub's efficiency board.
- **v0.5 Sandbox tracks.** Done. A track editor in the browser (drag, add and remove corners, width, start line, direction), tracks saved in the browser and shared by link with the whole track in the URL. The racing line, minimap and ghosts work on every track; ghosts are kept per layout. Elevation is not in yet (tracks are flat).
- **v0.6 Online racing.** Done. Friends-only rooms by link with nicknames, on Cloudflare Workers and Durable Objects (see `server/README.md`). Players drive in their own browser in fixed ticks; the server replays every player's inputs through the same Rust physics (`crates/online`), so times and results are the server's. Other cars are drawn live, with a race order on the HUD and per-track leaderboards of server-checked laps. Cars collide: the server steps the pack together and sends each pushed player the push, which the browser applies by rolling back and replaying. Every browser runs on the server's clock, and each car's live position is passed straight on to the others and drawn where it is now (`web/src/netcode.ts`), so nobody waits on anyone else's connection.
- **Endless mode.** Done. A never-ending road generated from a random seed as you drive (`crates/spec/src/endless.rs`): the land changes every couple of kilometres between meadow, forest hills, desert and alpine passes, the road keeps to a 10% grade and can never cross itself, and the physics and renderer each build the same world from the seed. The renderer streams 128 m land tiles in three detail levels with trees baked in (about 130 draw calls for the whole view). The HUD counts distance, and your furthest run is kept.
- **Real circuits and barriers.** Eight real layouts from public map data (Silverstone, Suzuka with its crossover bridge, Spa-Francorchamps, Monza, Interlagos, Spielberg, Nürburgring GP, Catalunya), and barriers on every track: walls beyond the run-off, gravel traps on the outside of corners, both in the physics and drawn. Real elevation is not in yet (flat apart from Suzuka's bridge).
- **v0.7 Racing.** Done. Races against up to 11 computer drivers (`crates/sim/src/ai.rs`, `crates/web-sim/src/race.rs`): sprint, elimination, drift scoring and endurance with fuel and pit stops, plus the time trial. The drivers steer by pure pursuit with a cross-track term, read their own tyres' slip to stay at the limit, countersteer, race side by side and pass, and learn per corner where the ideal line is too fast for them (once per car, track and mode; the browser keeps it). Tyres heat, wear and flat-spot, cars dent and, in Realistic, damage costs power, drag and alignment. Assists (ABS, traction, stability, auto gears, steering aid) can be set per mode.
- **v0.8 Feel.** Wheel and pedals with force feedback, gamepad response curves, tyre heat and wear on the HUD, cameras (shake, FOV kick, chase, cockpit).
- **v0.9 Look.** Weather, time of day, particles and skid marks, new locations (mountain pass, night city, coast), trackside life, keeping the pixel style.
- **v0.10 Car culture.** Livery editor, dyno and telemetry graphs, a collection screen.
- **v0.11 Community.** A share hub with ratings, fairness classes, accounts with save sync, anti-cheat.
- **v0.12 Depth.** Done. Career (five tiers by class, stars), a daily challenge with a global board of server-judged runs, free roam with a test bench and the Proving Ground track, replays with TV and orbit cameras, photo mode, live spectating and video clips.
- **v0.13 Efficiency.** Done. A robot drives the NEDC cycle (`crates/sim/src/cycle.rs`) for fuel and energy per km; it is checked against published NEDC figures (`docs/validation.md`), shown in the garage, and repeated on the server to rank shared builds per class on the hub's MOST EFFICIENT board. Engine friction now scales with displacement, a new spec field.
- **v1.0 Launch.** Built, waiting on the items only Dev can do (server deploy, domain). AUTO quality holds the frame rate by drawing fewer lines and particles when it falls, and keeps a lower level only when that measurably helps (`web/src/quality.ts`); QUALITY setting (AUTO, HIGH, LOW). Phone layouts in portrait and landscape with the touch controls clear of the HUD; the main menu fits short screens. A first-run welcome, synthesised menu sounds and menu music with its own volume. The renderer module is preloaded with the page: the title shows in about 1 s on a fast line and 2.5 s at 20 Mbps uncompressed (less with the host's compression). Still open: a custom domain, and wasm-opt in the deploy build.
- **Menus and showroom (after v1.0).** The title has four entries: PLAY (quick race with the last setup, career, daily challenge, endless, free roam, custom race), GARAGE, ONLINE (with the community hub) and SETTINGS (tabs for controls, display, sound, ghosts and aids, plus the look dials). Custom race keeps start, time, weather and assists behind MORE OPTIONS. The garage is a showroom: the turntable fills the screen, ◀ ▶ pick the car, four key figures show as bars, and UPGRADES, PAINT, DYNO and MY BUILDS (the old collection) open in a side panel while the car stays in view. DRIVE fits what is on show and goes to PLAY.
- **Beyond.** New vehicle types (bikes, trucks, boats, aircraft) on the same generic part model. Plan for growing the code into a multi-game engine: `docs/ENGINE-PLAN.md` (parked).

## Open questions (decided later)
- What players bring when importing a part (3D model + numbers, or description only). For now: part files only.
- Fairness rules for custom cars in online racing. For now: cars with imported parts race unrated and off leaderboards.
- Flat pixel art vs low-resolution 3D: leaning low-resolution 3D.
- Licensing for real car brands in the public release, or "inspired by" designs instead.

## Design mockups
- Art-style comparison, pixel in-game view and garage screen: https://claude.ai/artifact/MnhdAKh5BatVvdh2cBbiGy
