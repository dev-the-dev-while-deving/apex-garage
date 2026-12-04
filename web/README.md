# Browser app

The playable game. Plain TypeScript and DOM for the screens, two WebAssembly modules for the work:

- `apex_web` (`crates/web`): the renderer, on the main thread. WebGPU where the browser has it, WebGL2 otherwise.
- `apex_web_sim` (`crates/web-sim`): the physics, in a Web Worker (`src/sim-worker.ts`), so drawing never slows it.

`src/main.ts` runs the screens, input (keyboard, gamepad, touch), the HUD and the frame loop.
`src/audio.ts` synthesises the engine sound in an AudioWorklet, from the sound profile the physics worker works
out from the engine and exhaust (`crates/web-sim/src/sound.rs`): each cylinder's exhaust pulse fires at its point
in the cycle and goes down its pipe, so the firing order and layout give each engine its own beat.
`src/ghost.ts` records each lap and replays the best valid one as a see-through ghost car, stored per car build
and mode in the browser.
`src/garage.ts` is the garage screen. It sends its work to the physics worker, which has the validator and the
physics: the parts catalogue, checking an imported part, fitting parts to the car, and the robot driver's test
runs for the before/after comparison (`crates/web-sim/src/garage.rs`). The fitted build and imported parts are kept
in the browser (`apex.build`, `apex.parts`); the fitted vehicle file is passed to the worker when a session starts.
`make-kit.mjs` zips the part kit (`kit/`, the spec format, the standard car and `parts/`) into
`dist/apex-part-kit.zip` during the build, for the garage's PART KIT button.

## Build and run

```sh
bash web/vercel-install.sh   # once: Rust wasm target, wasm-bindgen CLI, npm packages
bash web/build.sh            # builds into web/dist
cd web/dist && python3 -m http.server 8000
```

## Hosting

Vercel builds from the repo with `vercel.json`: `web/vercel-install.sh` installs Rust, then `web/build.sh`
builds, and `web/dist` is served as static files. Every pull request gets a preview link.

## How the pieces talk

The worker steps the physics on its own clock and posts a 48-number state array (layout in
`crates/web-sim/src/session.rs`) about every 4 ms. The page draws with the latest one each animation frame and
sends the controls back. Telemetry and lap lists are fetched on request (the telemetry panel asks every 250 ms).

Append `?test` to the URL to expose `window.apexTest.finishRace()` for browser tests.
