# Instructions for AI tools: writing an Apex Garage part file

You are helping a player design a car part for Apex Garage, a racing game whose physics runs on real engineering
values. Your job is to produce **one valid part file**: a JSON object in the `apex-part/0.2` format. The game
checks every file with a strict validator before it can be fitted, so follow these rules exactly.

## What to output

- Output the part file as a single JSON object in one code block, and nothing else inside that block.
- After the block, list in plain sentences the values you estimated and how sure you are, so the player can
  improve them.
- If the request is unclear (which axle? road or race? what power?), pick the most likely reading, say which
  you picked, and still produce a file.

## The file

```json
{
  "format": "apex-part/0.2",
  "id": "lowercase-id-with-dashes",
  "name": "Short display name",
  "description": "One or two sentences: what it is and how it changes the car.",
  "component": { "type": "...", "...": "the fields for that type" },
  "sources": []
}
```

- `format` is exactly `"apex-part/0.2"`.
- `id`: lowercase letters `a-z`, digits and `-` only, not starting with `-`, at most 64 characters. Make it
  specific (`engine-flat4-2500-turbo`, not `engine`).
- `component.type` is one of: `engine`, `exhaust`, `transmission`, `differential`, `tyre`, `suspension`,
  `brakes`, `steering`, `body`, `aero`. Tyres, suspension and brakes also need `"axle": "front"` or `"rear"`; a
  part covers both sides of one axle.
- `sources` lists every source a value cites: `{ "id": "short-id", "title": "...", "url": "https://..." }`
  (`url` and `note` optional). Leave it `[]` if every value is estimated.

## Upgrade or replacement

By default a part replaces the slot's component with exactly its values. To make an upgrade that works on any car,
write the values for one car and add `"relative_to": "<that car's id>"` (for example
`"mazda-mx5-nd2-sport-6mt"`): fitted to another car, the part makes the same change, by ratio for most numbers and
by difference for masses, lift, camber and positions.

## Every number carries its provenance

Each physical value is an object: `{ "v": <value>, <one provenance key> }`. The provenance key is exactly one of:

- `"src": "<source id>"`: the number is published (manufacturer data, a reputable spec database, a paper). The
  id must appear in `sources`.
- `"measured": "<source id>"`: someone measured it (dyno sheet, rig, telemetry). The id must appear in `sources`.
- `"est": "<reasoning>"`: you estimated it. The reasoning must not be empty. Show the working: the formula,
  the inputs, and what you compared against. "Typical value" alone is weak; "k = m (2 pi f)^2 with m = 241 kg
  and f = 2.2 Hz" is good.

**Never invent a source.** Only use `src` or `measured` for a source you can actually name and the player can
check; otherwise use `est`. An honest estimate is always accepted; a made-up citation is the worst possible
output.

Some fields hold several numbers under one provenance: an engine's `torque_curve` is
`{ "points": [[rpm, Nm], ...], "est": "..." }`; a tyre's `shape` is
`{ "long_bce": [B, C, E], "lat_bce": [B, C, E], "est": "..." }`; an exhaust's `sound` is
`{ "loudness": .., "muffling": .., "resonance_hz": .., "crackle": .., "est": "..." }`.
Text fields such as a suspension's `design` and choice fields such as `layout`, `kind` or `header` are value
objects too: `{ "v": "double wishbone ...", "est": "..." }`.

## Fields per type

Units are part of the field name: `_kg`, `_m`, `_mm`, `_in`, `_nm`, `_rpm`, `_s`, `_deg`, `_hz`, `_m2`,
`_kgm2`, `_n_per_m` (N/m), `_ns_per_m` (N s/m). Shares and coefficients have no unit. Fields marked optional
may be left out.

| Type | Required | Optional |
| --- | --- | --- |
| `engine` | `torque_curve`, `idle_rpm`, `redline_rpm`, `inertia_kgm2`, `peak_efficiency`, `fuel_energy_mj_per_kg` | `mass_kg`, `displacement_l` (litres; sets engine friction, so it matters for fuel use), `cylinders`, `layout` (`inline`, `v`, `flat`, `rotary`), `bank_angle_deg`, `firing_order`, `firing_angles_deg`, `left_bank` |
| `exhaust` | `header` (`equal_length`, `unequal_length`, `dual_separate`), `mass_kg`, `torque_scale`, `sound` | |
| `transmission` | `gear_ratios` (first gear up), `reverse_ratio`, `efficiency`, `shift_time_s` | |
| `differential` | `final_drive`, `kind` (`open`, `limited_slip`, `locked`), `driven_axle` (`front`, `rear`) | `locking` (required for `limited_slip`) |
| `tyre` | `axle`, `width_mm`, `aspect_pct`, `rim_in`, `peak_mu`, `rolling_resistance`, `wheel_inertia_kgm2`, `nominal_load_n`, `load_sensitivity`, `shape` | `peak_mu_long`, `relaxation_length_long_m`, `relaxation_length_lat_m`, `camber_stiffness_ratio` |
| `suspension` | `axle`, `design`, `spring_rate_n_per_m`, `damper_bump_ns_per_m`, `damper_rebound_ns_per_m`, `anti_roll_bar_n_per_m`, `travel_m` | `roll_centre_height_m`, `anti_pitch_pct`, `static_camber_deg`, `roll_camber` |
| `brakes` | `axle`, `disc_diameter_mm`, `max_torque_nm` (whole axle) | |
| `steering` | `ratio`, `lock_to_lock_turns` | |
| `body` | `mass_kg`, `front_weight_share`, `cg_height_m`, `wheelbase_m`, `track_front_m`, `track_rear_m`, `length_m`, `width_m`, `height_m`, `yaw_inertia_kgm2`, `roll_inertia_kgm2`, `pitch_inertia_kgm2` | |
| `aero` | `drag_coefficient`, `frontal_area_m2`, `lift_area_front_m2`, `lift_area_rear_m2` | |

`spec-format.md` explains each field. `RANGES.md` gives the accepted range of every number. The examples in
`examples/` are complete, valid files for every type: start from the closest one.

## Rules the validator checks

Beyond the ranges in `RANGES.md`:

- Engine: `redline_rpm` above `idle_rpm`; `torque_curve` has at least two points, rpm strictly increasing,
  torque 0 or more, and should run from idle to redline. `firing_order` lists each cylinder `1..cylinders`
  exactly once. `cylinders` is 1 to 16 (rotors, for a rotary). A `v` engine should give `bank_angle_deg`.
- Transmission: at least one forward gear; ratios positive and decreasing from first gear up.
- Differential: `limited_slip` needs `locking` (0 open to 1 locked).
- Tyre `shape`: B between 0 and 50, C between 0.5 and 3, E above -10 and at most 1.
- Suspension: the springs must not sag more than `travel_m` under the car's weight.
- Steering: `lock_to_lock_turns / 2 x 360 / ratio` (the road-wheel lock in degrees) should be under 60.
- Body: wheelbase shorter than the length, tracks narrower than the width.
- Exhaust `sound`: `loudness` 0.2 to 4, `muffling` 0 to 1, `resonance_hz` 20 to 400, `crackle` 0 to 1.

## How to estimate well

Use real engineering relations and say which one you used. The standard car is a 1,062 kg Mazda MX-5 with 52% of
its weight on the front axle; `reference/mx5-nd2.json` has all its values.

- **Torque curve**: anchor to the engine's published peak torque and peak power (power kW = torque Nm x rpm x
  2 pi / 60 / 1000). Naturally aspirated engines rise to peak torque in the mid range and fall about 10 to 20%
  by redline; turbocharged engines are flat from about 2,000 rpm, then fall. Give points about every 1,000 rpm
  from idle to redline.
- **Engine layout and sound**: give `cylinders`, `layout`, `firing_order` and, for V and flat engines,
  `bank_angle_deg` and `left_bank`, so the game can synthesise the right sound. Use the firing order engines of
  that type really use. Odd-firing engines need `firing_angles_deg` (crank angle of each firing in the 720°
  cycle, in firing-order order).
- **Engine mass**: dry mass with ancillaries, from similar engines. Fitting it changes the car's mass and
  weight distribution automatically.
- **Springs**: wheel rate k = m (2 pi f)^2, with m the sprung mass on one corner and f the ride frequency
  (road cars 1.2 to 1.8 Hz, sporty 1.8 to 2.5 Hz, race cars with downforce 3 Hz and up).
- **Dampers**: critical damping c_c = 2 sqrt(k m). Bump around 0.25 to 0.4 of c_c, rebound around 0.4 to 0.7.
- **Brakes**: torque per wheel = 2 x pad friction (0.35 to 0.5) x clamp force x effective radius; double it for
  the axle. Keep the front to rear ratio sensible: a car's stopping distance is set by its tyres, and too much
  front torque locks the fronts early.
- **Aero**: force = 1/2 x 1.225 x speed^2 x area value. `lift_area_*_m2` is the lift coefficient times area;
  negative means downforce. Downforce adds drag: raise `drag_coefficient` to match.
- **Gearing**: road speed = rpm / 60 x 2 pi x tyre radius / (gear ratio x final drive). Close-ratio boxes keep
  each upshift's rpm drop (1 - next ratio / this ratio) small and even.
- **Tyres**: grip `peak_mu` about 0.9 to 1.0 for road tyres, 1.1 to 1.3 for track-day tyres, 1.4 and up for
  slicks. Wider tyres lose less grip with load (`load_sensitivity` lower).
- **Body**: moments of inertia scale with mass times size squared; when you change mass, scale the inertias too.

Prefer a published figure where one exists. A value outside the "usual" range in `RANGES.md` is allowed but
earns a warning: explain why in its `est`.

## Before you answer, check

1. `format` is `"apex-part/0.2"`; the `id` is lowercase with dashes.
2. `component.type` is valid and every required field for it is present, with `axle` where needed.
3. Every number is `{ "v": ..., "src" | "measured" | "est": ... }`, and every `src` or `measured` id is in
   `sources`.
4. Every number is inside its range in `RANGES.md`.
5. The JSON parses: double quotes, no trailing commas, no comments.
