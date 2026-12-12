# Vehicle and part spec format

Version: `apex-vehicle/0.2` for vehicles, `apex-part/0.2` for parts. (0.2 replaced the suspension roll-stiffness share with real spring, damper and anti-roll bar rates, and added tyre load sensitivity and body roll and pitch inertia.)

## The idea

A vehicle is a list of **components**. Each component fills one **slot** (`engine`, `tyre.rear`, ...).
A **part** is one component on its own: the unit players design (with any AI tool), upload and swap in.
Fitting a part replaces whatever is in its slot.

## Every value says where it comes from

Each physical value is an object with `v` (the value) and exactly one provenance key:

| Key | Meaning | Holds |
| --- | --- | --- |
| `src` | Published by a manufacturer or reputable reference | A source id from `sources` |
| `measured` | Measured on a rig, track or in telemetry | A source id from `sources` |
| `est` | Estimated | The reasoning, so someone can check or improve it |

```json
"mass_kg": { "v": 1062, "src": "mazda-usa-2020" },
"cg_height_m": { "v": 0.46, "est": "Typical for a low front-engined roadster; needs measurement." }
```

Units are in field names (`_kg`, `_m`, `_nm`, `_rpm`, `_mm`, `_in`, `_s`). Shares and coefficients have no unit.

## Car slots

Every car fills these slots exactly once:

| Slot | Component `type` | Key values |
| --- | --- | --- |
| `engine` | `engine` | `torque_curve` points `[rpm, Nm]`, `idle_rpm`, `redline_rpm`, `inertia_kgm2`, `peak_efficiency`, `fuel_energy_mj_per_kg`; optional `mass_kg`, and for the sound `cylinders`, `layout` (`inline`, `v`, `flat`, `rotary`), `bank_angle_deg`, `firing_order`, `firing_angles_deg` (odd-firing engines), `left_bank`; for a turbo with noticeable lag `boost_share` (share of full-throttle torque that waits for boost) and `spool_s` (boost time constant at peak-torque rpm); for a hybrid, `hybrid` with `motor_kw`, `store_mj`, `efficiency` (one way) and optional `exhaust_recovery_kw` (the torque curve then includes the motor's share) |
| `transmission` | `transmission` | `gear_ratios` (first gear up), `reverse_ratio`, `efficiency`, `shift_time_s` |
| `differential` | `differential` | `final_drive`, `kind` (`open`, `limited_slip`, `locked`), `driven_axle`, `locking` (limited-slip only) |
| `tyre.front`, `tyre.rear` | `tyre` | `width_mm`, `aspect_pct`, `rim_in`, `peak_mu` (cornering), optional `peak_mu_long` (braking and acceleration, defaults to `peak_mu`), `rolling_resistance`, `wheel_inertia_kgm2`, `nominal_load_n`, `load_sensitivity`, `shape` (magic-formula `[B, C, E]`); optional `relaxation_length_long_m` (default 0.15), `relaxation_length_lat_m` (default 0.4), `camber_stiffness_ratio` (default 0.1), `tread_depth_mm` (default 6, 0 for a slick; sets the aquaplaning speed) |
| `suspension.front`, `suspension.rear` | `suspension` | `design`, `spring_rate_n_per_m`, `damper_bump_ns_per_m`, `damper_rebound_ns_per_m`, `anti_roll_bar_n_per_m`, `travel_m` (all wheel rates, per side); optional geometry: `roll_centre_height_m`, `anti_pitch_pct` (anti-dive at the front, anti-squat at the rear), `static_camber_deg`, `roll_camber` (wheel lean per degree of body roll) |
| `brakes.front`, `brakes.rear` | `brakes` | `disc_diameter_mm`, `max_torque_nm` (whole axle) |
| `steering` | `steering` | `ratio`, `lock_to_lock_turns` |
| `body` | `body` | `mass_kg`, `front_weight_share`, `cg_height_m`, `wheelbase_m`, tracks, dimensions, `yaw_inertia_kgm2`, `roll_inertia_kgm2`, `pitch_inertia_kgm2` |
| `aero` | `aero` | `drag_coefficient`, `frontal_area_m2`, `lift_area_front_m2`, `lift_area_rear_m2` (negative = downforce); optional `ride_height_m` with `ride_height_gain` for ground effect |

A car may also fill these optional slots:

| Slot | Component `type` | Key values |
| --- | --- | --- |
| `exhaust` | `exhaust` | `header` (`equal_length`, `unequal_length`, `dual_separate`), `mass_kg`, `torque_scale` (1.0 for stock), `sound` (`loudness`, `muffling`, `resonance_hz`, `crackle`, with one provenance for the block) |

Fitting a part whose component records its mass (an engine's `mass_kg`, an exhaust's `mass_kg`) changes the
body's mass and front weight share by the difference; those body values then become estimates that say why.

The shape is not car-specific: other kinds of transport will add component types and slot lists.

## Reference performance

`reference_performance` lists real-world figures (0-60 mph, 0-100 km/h, quarter mile, top speed) with a source
and conditions. The physics is tested against them.

## Validation

`cargo run -p apex-spec --bin apex-validate -- FILE...` checks files and prints:

- **Errors**: the file cannot be simulated. Missing or duplicate slots, impossible values (negative mass,
  efficiency above 65%), rpm or gear ratios out of order, unknown source ids, estimates without a reason,
  wheelbase longer than the body, and similar.
- **Warnings**: possible but unusual for a road car, worth a second look (a 5,000 kg car, a 1,500 kW engine).
- **Provenance summary**: how many values are published, measured or estimated.

`apex-validate --ranges FILE...` prints every range it checked across the files as Markdown (this is how
`kit/RANGES.md` is made).

## Files

- `vehicles/mx5-nd2.json`: the standard car.
- `parts/`: the parts built into the garage: `engine-*.json` (eleven engine types), `exhaust-*.json` (five
  exhausts) and `example-sticky-tyres.json`. CI validates every one, and the tests fit each to the standard car and
  run the robot driver. Their values are illustrative estimates of a typical engine or system of that kind, not of
  any one production part. There is at least one for every slot: coilovers, a limited-slip diff, big brakes,
  an aero kit, a close-ratio gearbox, a quick steering rack and lightweight body panels as well as the engines and
  exhausts.
- `kit/`: the part kit players download from the garage (`web/make-kit.mjs` zips it with this file, the standard
  car and `parts/`). `kit/RANGES.md` and `kit/part.schema.json` are generated from the validator; the tests fail
  when they are out of date, and each file says how to regenerate it.
- `tracks/test-loop.json`: the test track. `tracks/hill-loop.json`: a hilly test track.

## Tracks

A track file (`apex-track/0.1`) describes a closed circuit:

- `width_m`: asphalt width.
- `kerb_width_m`: kerb width outside each edge on corners tighter than 160 m radius (default 0.9 m).
- `control_points`: `[x, y]` or `[x, y, height]` points in metres, in driving order. The centreline is a smooth
  curve through them (heights included); the start line is at the first point, facing the second. A height is
  above the surrounding ground level (0 m), from -200 to 200 m; a point without one is at 0. The road is level
  across its width. Beyond the kerbs the land eases back to ground level over 60 m, so a raised road sits on a
  hill and a lowered one runs through a cutting (`apex_spec::Terrain`, shared by the physics and the renderer).
- `runoff_m`: run-off from the asphalt edge to the barriers on straights (default 12 m, 2 to 60 m); the outside
  of corners gets 60% more, over a gravel trap. Where two stretches come closer the wall sits halfway between
  them, every narrowing is tapered (at most 0.6 m in per 2 m), and where the track crosses itself on a bridge
  both stretches run between walls just past the kerbs. `null` leaves the circuit open, with no barriers. A car
  that touches a wall takes an impulse (little bounce, scraping friction), booked in its energy ledger as
  contact work, and dents in Realistic (`apex_sim::contact::wall`).
- `source`: for real circuits, where the layout comes from (data source and licence).
- `scenery`: how many trees to scatter, and the seed that places them, so the file stays small.

The physics reads the same file for the ground under each wheel (asphalt, kerb, gravel or grass, each with its
own grip and rolling resistance), and the renderer turns it into the track mesh. `Track::problems` lists anything
that makes a track unusable: a bad width, fewer than 4 points or points closer than 2 m, a circuit shorter than
200 m or longer than 50 km, or one that runs into itself (two stretches closer than the full width of asphalt
and kerbs while far apart along the track, unless one passes at least 5 m over the other on a bridge), or a
slope steeper than 30%. The game refuses such a track and the editor shows the reasons.

Where the track crosses itself, lookups that take a height pick the road at that height, so a car on the bridge
drives on the bridge and one below drives under it; the land under a bridge follows the lower road.

The built-in real circuits (Silverstone, Suzuka, Spa-Francorchamps, Monza, Interlagos, Spielberg, Nürburgring GP,
Catalunya) are laid out from the TUM racetrack database: OpenStreetMap centrelines (ODbL) with satellite-measured
widths (LGPL-3.0), thinned to control points within 0.75 m of that centreline; each file's `source` says so.
Widths under 12 m are raised to 12 m, the FIA's figure for new permanent circuits. They are flat apart from
Suzuka's crossover (estimated heights).

Players make tracks in the browser (PLAY › CUSTOM RACE › CHANGE TRACK). Saved tracks live in the browser's storage, and
a share link carries the whole track in the URL after `#track=`: `[name, width, kerb width, scenery seed, x0, y0,
x1, y1, ...]` with points in half metres, plus, for a hilly track, one last element listing the corner heights
in tenths of a metre (older links have none and read as flat), as JSON, deflated and base64url-encoded (`z` prefix; `j` when the
browser cannot deflate). No server is involved. Ghosts are kept per track layout.

## Upgrades: `relative_to`

A part file may name the vehicle its values were written for with `"relative_to": "<vehicle id>"`. It is then an
upgrade rather than a replacement: on any other car it makes the same change to that car's own component as it
makes to the reference car's. Numbers change by the same ratio (stiffer springs, more brake torque), or by the
same amount for signed values, positions and masses (lift areas, camber, roll centre, kilograms saved). Words and
choices (a differential's kind) come from the part; `driven_axle` stays as the car has it, and a list of a
different length (gear ratios on a car with more gears) is left alone. On the reference car itself the part's
values apply exactly. All the built-in upgrades are written for the MX-5; engines and exhausts are whole units
and replace what's fitted.

## Per-car upgrades (`apex-upgrade/0.1`)

Files in `upgrades/<car>/` are written by `tools/upgrades.py` (edit that, then run it). An upgrade is made for
particular cars (`fits`, vehicle ids) and, unlike a part, changes some of the car's own values instead of
replacing a whole component:

- `changes`: `{slot, field, add | scale | set | shape, est | src}`. `shape` is for a curve: `[x, factor]` points multiplying it by a factor that changes along it (a turbo kit's torque gain by rpm). `set` can give a value the car does not have yet (a turbo kit's `boost_share`). Every change says why (`est`) or cites a source; the
  changed value becomes an estimate whose note keeps the car's own provenance and adds the upgrade's reason. A
  change to `body.mass_kg` can give `front_share`, the share of the added mass on the front axle, so the weight
  distribution moves too.
- `component` (optional): replaces the car's component in that slot, as a part would (an exhaust system).
- `category` (where the garage lists it) and `group` (one upgrade per group: a car carries one wing).
- `look`: what shows on the car. `pieces` name the car's kit pieces (modelled in `tools/blender/kit.py`, listed per
  car in `tools/blender/cars.py` `kit=`); a piece named `<group>-stock` is the car's own and is hidden when an
  upgrade fits a piece of that group. `rim` names a rim design (`crates/render/src/bodies.rs` `RIMS`), `ride_mm`
  lowers the body, `track_mm` moves the wheels out.

A built car records its fitted looks in the vehicle file's `looks`, so the renderer draws the same car the
physics drives, in the garage and on track.

## Body `style`

Optional on `body`: `roadster` (default), `hatchback`, `coupe`, `mid_engine` or `formula`. Only the renderer
reads it.

