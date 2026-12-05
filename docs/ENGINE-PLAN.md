# Engine plan: from Apex Garage to a multi-game engine

Status: **plan only, parked.** Dev asked for the plan and to leave it aside (2026-12-05). Nothing here is
scheduled. Pick it up by choosing a second game (section 5) and starting Phase 1.

## 1. Goal

Grow the Apex Garage code into an engine that powers several games and simulations, not just car racing,
in line with the long-term vision in `docs/PLAN.md` (all forms of transport, real-world efficiency gains).
Working name below: **the engine** (a name is a promotion decision, see section 7).

What should carry over to every game:

- Rust core compiled to WebAssembly, running in the browser with no install.
- Deterministic fixed-step physics (1 ms substeps), so a run replays exactly, on any machine and on the server.
- Data-driven machines built from parts with real values and provenance (published / measured / estimated).
- The energy ledger: every joule in and out is accounted for, so efficiency claims can be proven.
- The custom pixel renderer with live style dials and presets.
- Server-checked online play: the server replays inputs through the same Rust physics.
- Bring-your-own-AI part kits: a JSON Schema plus validator any AI can target.

## 2. What is general today and what is car-specific

Measured from the code on main (about 21,600 lines of Rust in `crates/`).

| Area | Already general | Car-specific today |
| --- | --- | --- |
| `crates/spec` | `Q` values with provenance, `Curve`, `Source`, `Reference`, the validator pattern, JSON Schema generation, terrain and endless world generation | `VehicleKind` has only `Car`; `Component` mixes general parts (engine, mass) with road parts (tyres, axles, diff); `BodyStyle`, `EngineLayout`, exhaust; `track.rs` is a road track |
| `crates/sim` | `rigid.rs` (6-DoF body), `world.rs` fixed stepping, `energy.rs` ledger, `ground.rs` heightfield, `contact.rs`, `controls.rs` pattern, `mode.rs` (Realistic / Fun / Sandbox) | `vehicle.rs`, `tyre.rs`, `powertrain.rs` (clutch, gears, diff), `racing_line.rs`, `ai.rs` (pure pursuit on a road), `cycle.rs` (NEDC), `condition.rs` (tyre heat, dents) |
| `crates/render` | `renderer.rs`, `scene.rs` (`DrawItem`, `Camera`), `style.rs` dials, `atmosphere.rs` (sky, weather, time of day), `mesh.rs`, `headless.rs` | `car.rs`, `bodies.rs`, `livery.rs` slots, `kit_list.rs`, `track.rs`, `endless.rs` road tiles |
| `crates/online` | Input replay and authoritative stepping | Lap timing, race order, car collisions |
| `crates/web`, `crates/web-sim`, `web/` | Worker split, input (keyboard, gamepad, wheel, touch), quality governor, audio plumbing, accounts, sharing | Garage, races, career, daily, hub screens are all car racing |

Summary: the foundations (physics stepping, rigid bodies, energy, provenance, renderer, net replay) are
already general. The coupling is mostly at the top: one `Vehicle` type that assumes four wheels on a road,
and a renderer and UI that assume a car on a track.

## 3. Target architecture

Split into an engine layer and game layers. Same workspace, new crate names; games depend on the engine,
never the other way round.

```
engine/
  core        fixed-step clock, determinism helpers, ECS-lite entity store, events, save/replay format
  spec        Q + provenance, Curve, Source, validator framework, schema export (from crates/spec)
  physics     rigid bodies, joints, contacts, ground/heightfield, fluids (air, water), energy ledger
  parts       generic part interfaces: PowerSource, Storage (fuel, battery), Transmission,
              Contact (tyre, hull, skid, rotor blade), Surface (aero/hydro foil), Mass, Controller
  render      wgpu renderer, scene graph, style dials, atmosphere, particles, headless capture
  net         input-replay server model, rollback, rooms (from crates/online)
  web         wasm entry, worker bridge, input devices, audio, quality governor
  editor      in-browser world and part editor (new, see section 4)

games/
  apex-garage cars: tyres, drivetrain, tracks, racing, career (everything car-specific moves here)
  <second>    the proof game (section 5)
```

Key design decisions:

1. **A machine is a graph of parts.** Replace the single `Vehicle` with a `Machine`: a rigid body (or a few
   joined bodies) plus parts that exchange force, torque and energy through typed ports. A car is
   engine → gearbox → diff → 4 tyres. A boat is motor → shaft → propeller + hull. A drone is battery → 4 rotors.
   The energy ledger attaches to ports, so it works for every machine without extra code.
2. **Parts register themselves.** Each game adds part kinds through a trait plus a spec schema. The
   validator and the AI part kit are generated per part kind, so bring-your-own-AI works for every game.
3. **Media are pluggable.** Ground is one medium; add water (buoyancy, wave height field, hydrodynamic drag)
   and air (density by altitude, wind field). Parts query the medium they touch.
4. **Keep determinism a hard rule.** No floats from the platform clock, fixed substeps, seeded randomness.
   This is what makes server-checked results, replays, ghosts and daily challenges work in every game.
5. **ECS-lite, not a full ECS.** A small entity store with plain Rust structs keeps WASM size and compile
   times low. Bring in a full ECS only if a game needs thousands of active entities.
6. **Renderer stays pixel-first but not pixel-only.** The style dials already reach "clean"; expose them as
   a per-game preset so a game can ship a different look.

## 4. Editor and tooling

- **World editor in the browser.** Generalise the v0.5 track editor: place terrain, water, paths, props and
  spawn points; share by link as today. Tracks become one kind of world.
- **Part and machine editor.** Visual part graph (what connects to what), live validation, and a test bench
  (today's free roam test bench, generalised) that runs the robot driver or pilot and shows the ledger.
- **Asset pipeline.** A Blender export path for meshes into the pixel renderer (bodies are hand-built in
  `bodies.rs` today), with a size budget check.
- **Headless runner.** `headless.rs` plus the physics report bin become one CLI: run a scenario, emit
  validation tables and screenshots. Every game gets a `validation.md` the same way cars do.
- **Templates.** `cargo generate`-style starter for a new game: one machine, one world, one mode.

## 5. Second game to prove reuse

The second game should be small, reuse a lot, and still prove the engine is not a car engine in disguise.
Options, roughly cheapest first:

| Option | Reuses | New engine work | Proves | Size |
| --- | --- | --- | --- | --- |
| **A. Motorbike / e-bike** | tyres, powertrain, tracks, AI, racing | two-wheel balance and lean, rider model | parts graph with a different wheel count | Small |
| **B. Electric boat racing** | engine and battery parts, energy ledger, endless world, renderer, online | water medium (buoyancy, waves, hull drag), propeller part | the engine handles a new medium | Medium |
| **C. Drone / glider time trial** | rigid body, energy, renderer, online, ghosts | air medium, rotor and wing parts, 3D flight controls | full 6-DoF free flight | Medium |
| **D. Efficiency lab (simulation, not a game)** | everything in the NEDC robot | scenario scripting, charts | the "real-world efficiency" vision; good for promotion to engineers and students | Small |

**Recommendation: B, electric boat racing**, with D as a cheap companion. A boat forces the two most
important generalisations (machine-as-parts-graph and pluggable media) without the hard control problems
of bikes or flight, it fits the transport vision, and "the same engine runs cars and boats in your browser"
is an easy story to show. A is the cheapest if the goal is only a quick second title.

## 6. Phased milestones

Each phase keeps Apex Garage working and passing `cargo test`, the energy balance and `docs/validation.md`.

- **E0. Boundaries (no behaviour change).** Move general modules into `engine/*` crates, car code into
  `games/apex-garage`. Add a CI check that engine crates do not depend on game crates. Validation output
  must be byte-identical before and after.
- **E1. Machine and parts graph.** Introduce `Machine`, part traits and energy ports; re-express the car as
  a part graph. Validation figures unchanged within today's tolerances.
- **E2. Media.** Add the water and air media behind a `Medium` trait; ground becomes one implementation.
  Unit tests: Archimedes buoyancy, drag against textbook values.
- **E3. Second game, vertical slice.** One boat, one water world, time trial, ghost, online replay. Its own
  validation table against published figures for a real electric boat.
- **E4. Editor.** World editor and part-graph editor shared by both games; part kits generated per game.
- **E5. Engine release.** Docs site, template project, examples, licence decided, public devlog.

Rough size: E0 and E1 are the bulk of the risk (refactor under validation); E2 and E3 are new code; E4 and
E5 are product work. Do them in order, one PR per phase, not stacked.

## 7. Is it innovative, and can it be promoted?

Yes, it can be promoted, with an honest pitch. Browser game engines exist (Bevy, Godot and Unity all
export to the web), so "a game engine in the browser" alone is not new. The combination is unusual:

- **Physics you can check.** Every value carries provenance and the energy books close; results are
  compared with published real-world figures in a public validation table.
- **Server-verified, deterministic.** The same Rust physics runs in the browser and on the server, so
  leaderboards and daily challenges are judged by replaying inputs, not trusting clients.
- **Bring your own AI.** Machines are built from parts any AI can design against a published schema, and
  the engine validates them.
- **Efficiency as gameplay.** Players compete on energy use as well as speed, and the long-term aim is
  real design insights.
- **Runs anywhere.** No install, pixel renderer tuned for low-end devices, phones included.

Promotion ideas, cheapest first:

1. A devlog series (the Instagram style already in `insta/`) built around "same engine, new machine".
2. A short video: car → boat in the same browser tab, with the energy ledger on screen.
3. Posts in Rust, WebGPU and game-dev communities (r/rust, r/gamedev, This Week in Rust) on determinism
   and server replay in WASM.
4. A demo for schools and engineering clubs using the efficiency lab.

Decisions for Dev before promoting:

- **Name and branding** for the engine, separate from Apex Garage. Check the name is free.
- **Licence**: closed, source-available, or open source (for example MIT/Apache for the engine, with the
  games kept closed). Open-sourcing the engine helps promotion most; it is hard to undo.
- **Real-brand content**: car and boat makes and models in promo material may need licences; use
  inspired-by designs where unsure (same caveat as the MX-5).
- **Claims**: say "validated against published figures" only where `validation.md` shows it, with the
  tolerance.
