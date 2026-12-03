# Apex Garage

A browser racing game and vehicle-physics platform. Drive a standard car, then design your own parts
(with help from any AI tool), upload them, and test whether they make the car faster or more efficient.

Everything runs in the browser: a Rust core compiled to WebAssembly does the physics and the rendering
(custom pixel-art renderer on WebGPU, WebGL2 fallback). TypeScript is used only for menus and UI.

## Layout

| Path | What it is |
| --- | --- |
| `crates/spec` | The vehicle spec format: a vehicle is an assembly of components with physical data and provenance. |
| `crates/sim` | Vehicle physics: suspension, tyres, drivetrain, brakes, aero, energy accounting, game modes, validation. See `docs/physics.md`. |
| `vehicles/` | Vehicle files. `mx5-nd2.json` is the standard car. |
| `parts/` | Part files players can fit, e.g. upgrades. |
| `crates/render` | Custom pixel-art renderer with live style dials and presets. See `docs/rendering.md`. |
| `tracks/` | Track files. `test-loop.json` is the test track. |
| `crates/web` | WebAssembly entry point for the browser. |
| `web/` | Browser app (TypeScript UI). |
| `docs/` | Plan and design notes. Start with `docs/PLAN.md`. |

## Running the checks

```sh
cargo test
cargo run -p apex-spec --bin apex-validate -- vehicles/*.json parts/*.json
cargo run --release -p apex-sim --bin apex-physics-report -- vehicles/*.json > docs/validation.md
cargo run --release -p apex-render --example test_lap -- target/test-lap   # sample frames, needs a GPU or lavapipe
```

The spec format is described in `docs/spec-format.md`, the physics in `docs/physics.md`, how the
simulated MX-5 compares with the real one in `docs/validation.md`, and the renderer in `docs/rendering.md`.
