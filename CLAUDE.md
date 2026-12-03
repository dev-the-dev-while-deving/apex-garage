# Working on Apex Garage

- Read `docs/PLAN.md` first: it is the source of truth for goals, principles and steps.
- Rust workspace: `crates/spec` (vehicle spec format), `crates/sim` (physics), `crates/render` (custom renderer), `crates/web` (WebAssembly entry point). `web/` holds the browser app.
- Every physical value in a vehicle file must carry provenance: published (with a source), measured, or estimated.
- Physics changes must keep the energy balance closing and the real-data validation tests passing. Read `docs/physics.md` first.
- After changing physics or a vehicle file, regenerate `docs/validation.md` with `cargo run --release -p apex-sim --bin apex-physics-report -- vehicles/*.json > docs/validation.md`.
- Tune only estimated values to match reference figures, and say so in the value's `est` note.
- Run `cargo test` before pushing.
