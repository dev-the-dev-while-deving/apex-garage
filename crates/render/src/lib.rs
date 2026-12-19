//! Apex Garage's own renderer, built on wgpu (WebGPU, with a WebGL2 fallback in the browser).
//!
//! The 3D world is drawn at low resolution, finished with a pixel-art pass (outlines, stepped light,
//! palette and dithering) and blown up to the screen with square pixels. Every part of the look is a
//! dial in [`StyleDials`], and presets are saved sets of dials. See `docs/rendering.md`.

pub mod atmosphere;
pub mod bodies;
pub mod car;
pub mod city;
pub mod endless;
pub mod engines;
pub mod film;
pub mod gore;
pub mod kit;
pub mod kit_list;
pub mod landmarks;
pub mod livery;
pub mod mesh;
pub mod places;
pub mod postcards;
pub mod props;
pub mod renderer;
pub mod roadlife;
pub mod roadside;
pub mod rules;
pub mod scene;
pub mod street;
pub mod style;
pub mod track;
pub mod traffic;
pub mod tunnel;
pub mod waves;
pub mod wonders;

#[cfg(not(target_arch = "wasm32"))]
pub mod headless;

pub use atmosphere::{Atmosphere, Conditions, Weather};
pub use bodies::Detailed;
pub use car::{
    body_meshes, car_items, car_items_open, car_mesh_data, cockpit_items, driver_eye, CarDims,
    CarLook, CarMeshes, CarPose, EngineMeshes, Fitted, WheelPose,
};
pub use endless::EndlessScene;
pub use film::Film;
pub use livery::{Livery, LiveryGpu, Pattern, MAX_LIVERIES};
pub use mesh::{MeshData, Rim, Vertex};
pub use renderer::{FrameInfo, Renderer};
pub use scene::{Camera, DrawItem, Lamp, MeshId, Scene};
pub use street::{StreetLamp, StreetLight};
pub use style::{StyleDials, MAX_PALETTE, PRESETS};
pub use track::{racing_line_mesh, scenery_items, track_mesh};

/// Re-exported so callers use the same wgpu version as the renderer.
pub use wgpu;
