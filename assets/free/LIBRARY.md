# Wider free model library (kept outside the repo)

1,918 models in 18 packs, downloaded 2026-12-18 and kept as `library.tar.gz` in the project files
(`free-assets/more/`), not in git (71 MB). Unpack it and run
`cargo run --release -p apex-render --example asset_shots -- <out> library <lib-dir>` for a thumbnail of every
model, or `... -- <out> scenes <lib-dir>` for the night scenes (avenue, country road, harbour).

| Pack folder | Models | Source | Licence |
|---|---|---|---|
| `kenney-*` (city-commercial, city-industrial, city-suburban, city-roads, road, nature, retro-urban, train, watercraft, car, modular-buildings, building, factory, survival) | 1,534 | Kenney (kenney.nl), via the full-library mirror github.com/shorepine/kenney @ 3694c68 (`3d/<kit>`) | CC0 1.0 |
| `kaykit-city` | 41 | KayKit City Builder Bits 1.0 by Kay Lousberg, github.com/KayKit-Game-Assets/KayKit-City-Builder-Bits-1.0 @ 6397691 | CC0 1.0 (credit optional) |
| `kq-nature-countryside-low-poly-3d-models` | 65 | Kayque Rotondo, github.com/kayquer/nature-countryside-low-poly-3d-models @ b0a362a | CC0 1.0 (LICENSE in repo) |
| `kq-retro-town-buildings-low-poly-3d` | 71 | Kayque Rotondo, github.com/kayquer/retro-town-buildings-low-poly-3d @ f77b3e7 | CC0 1.0 (LICENSE in repo) |
| `kq-kit-cidade-lowpoly` | 207 | Kayque Rotondo, github.com/kayquer/kit-cidade-lowpoly @ 4545073 | CC0 1.0 (LICENSE in repo) |

The three `kq-` packs are from a single independent author (published 2026); their repos carry the CC0 text, but
check them again before shipping. Kenney and KayKit are long-established CC0 sources.
