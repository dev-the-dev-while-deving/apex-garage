# Free assets (not used by the game yet)

Downloaded 2026-12-18 to try in our own renderer: `cargo run --release -p apex-render --example asset_shots -- <out-dir>`.
Kenney models are drawn with vertex colours sampled from each kit's `colormap.png` (our renderer has no mesh textures).

| Folder | What | Source | Licence |
|---|---|---|---|
| `kenney/city/` | 15 city tiles: 4 houses, garage, roads (straight, corner, split, crossing, lamp posts), pavement, fountain, grass, trees | Kenney, Starter Kit City Builder, github.com/KenneyNL/Starter-Kit-City-Builder @ 4535092 (`models/`) | CC0 1.0 (models); repo code MIT, not copied |
| `kenney/racing/` | 12 pieces: track straight, corner, bump, finish arch, tents, forest/empty/tent decorations, 4 pickup trucks | Kenney, Starter Kit Racing, github.com/KenneyNL/Starter-Kit-Racing @ 2f2e5f2 (`models/`) | CC0 1.0 (models) |
| `kenney/nature/` | grass tufts, flag, round grass platform | Kenney, Starter Kit 3D Platformer, github.com/KenneyNL/Starter-Kit-3D-Platformer @ 3fa8a04 (`models/`) | CC0 1.0 (models) |
| `terrain/alps/` | 9 elevation tiles (zoom 12, x 2134-2136, y 1456-1458): Zermatt and the Matterhorn, ~20 km square | AWS Terrain Tiles (Mapzen/Tilezen), s3.amazonaws.com/elevation-tiles-prod/terrarium | Open data, attribution required (below) |

CC0 needs no credit; we credit Kenney (kenney.nl) anyway.

Terrain attribution to show in the game's credits if these tiles ship: "Terrain: Mapzen / AWS Terrain Tiles. Europe
terrain data produced using Copernicus data and information funded by the European Union - EU-DEM layers. SRTM and
GMTED2010 terrain data courtesy of the U.S. Geological Survey." Full list: github.com/tilezen/joerd/blob/master/docs/attribution.md

## In the game

`crates/render/assets/props.bin` holds 39 of these models, baked by `asset_shots bake` (list in that example's
`PROPS`): countryside models from kayquer's "nature-countryside-low-poly-3d-models" (CC0), city cars and street
furniture from KayKit City Builder Bits (CC0), containers, ships, tug and buoy from Kenney's Watercraft Kit (CC0).
Sources and commits: `LIBRARY.md`.
