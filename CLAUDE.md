# Working on Apex Garage

- Read `docs/PLAN.md` first: it is the source of truth for goals, principles and steps.
- Rust workspace: `crates/spec` (vehicle spec format), `crates/sim` (physics), `crates/render` (custom renderer), `crates/web` (WebAssembly entry point). `web/` holds the browser app.
- Every physical value in a vehicle file must carry provenance: published (with a source), measured, or estimated.
- Physics changes must keep the energy balance closing and the real-data validation tests passing.
- Run `cargo test` before pushing.
