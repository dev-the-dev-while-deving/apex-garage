# Value ranges

Every number the validator checks, with the range it accepts and the range usual for road cars. A value outside
the first range is an error and the part is rejected; outside the second it is a warning, and the part is still
accepted. Generated from the validator; regenerate with
`cargo run -p apex-spec --bin apex-validate -- --ranges vehicles/mx5-nd2.json vehicles/hot-hatch-gti-mk8.json vehicles/rotary-rx8.json vehicles/flat6-cayman-gt4.json vehicles/v8-gt-amg-gt.json vehicles/v10-supercar-lfa.json vehicles/f1-2025.json parts/*.json`.

Other rules: see "Rules the validator checks" in AI-INSTRUCTIONS.md.

## `engine`

| Field | Possible (error outside) | Usual for road cars (warning outside) |
|---|---|---|
| `idle_rpm` | 100 to 5000 | 500 to 1200 |
| `redline_rpm` | 1000 to 25000 | 4000 to 9500 |
| `inertia_kgm2` | 0.001 to 10 | 0.05 to 0.6 |
| `peak_efficiency` | 0.01 to 0.65 | 0.2 to 0.45 |
| `fuel_energy_mj_per_kg` | 1 to 150 | 40 to 48 |
| `mass_kg` | 1 to 5000 | 50 to 400 |
| `displacement_l` | 0.02 to 30 | 0.6 to 8.5 |
| `bank_angle_deg` | 10 to 180 | 15 to 180 |
| `hybrid.motor_kw` | 1 to 2000 | 10 to 400 |
| `hybrid.store_mj` | 0.01 to 500 | 0.5 to 300 |
| `hybrid.efficiency` | 0.5 to 1 | 0.8 to 0.98 |
| `hybrid.exhaust_recovery_kw` | 0 to 500 | 0 to 120 |

## `transmission`

| Field | Possible (error outside) | Usual for road cars (warning outside) |
|---|---|---|
| `reverse_ratio` | 0.1 to 20 | 2.5 to 5.5 |
| `efficiency` | 0.3 to 1 | 0.85 to 0.99 |
| `shift_time_s` | 0 to 5 | 0.02 to 1 |

## `differential`

| Field | Possible (error outside) | Usual for road cars (warning outside) |
|---|---|---|
| `final_drive` | 0.5 to 20 | 2 to 5.5 |
| `locking` | 0 to 1 | same |

## `tyre`

| Field | Possible (error outside) | Usual for road cars (warning outside) |
|---|---|---|
| `nominal_load_n` | 100 to 100000 | 1500 to 8000 |
| `load_sensitivity` | 0 to 0.9 | 0.05 to 0.35 |
| `width_mm` | 50 to 600 | 145 to 355 |
| `aspect_pct` | 10 to 120 | 25 to 80 |
| `rim_in` | 8 to 30 | 13 to 22 |
| `peak_mu` | 0.1 to 3 | 0.7 to 1.6 |
| `peak_mu_long` | 0.1 to 3 | 0.7 to 1.8 |
| `rolling_resistance` | 0.0005 to 0.1 | 0.006 to 0.02 |
| `wheel_inertia_kgm2` | 0.05 to 20 | 0.4 to 3 |
| `relaxation_length_long_m` | 0.01 to 3 | 0.05 to 0.5 |
| `camber_stiffness_ratio` | 0 to 1 | 0.03 to 0.25 |
| `relaxation_length_lat_m` | 0.02 to 5 | 0.15 to 1.2 |
| `tread_depth_mm` | 0 to 30 | 0 to 10 |

## `suspension`

| Field | Possible (error outside) | Usual for road cars (warning outside) |
|---|---|---|
| `roll_centre_height_m` | -0.3 to 1 | -0.05 to 0.25 |
| `anti_pitch_pct` | -50 to 150 | 0 to 70 |
| `static_camber_deg` | -10 to 5 | -3.5 to 0.5 |
| `roll_camber` | -0.5 to 1.5 | 0.2 to 1 |
| `spring_rate_n_per_m` | 1000 to 1000000 | 12000 to 120000 |
| `damper_bump_ns_per_m` | 0 to 100000 | 500 to 8000 |
| `damper_rebound_ns_per_m` | 0 to 100000 | 800 to 12000 |
| `anti_roll_bar_n_per_m` | 0 to 1000000 | 0 to 80000 |
| `travel_m` | 0.01 to 1 | 0.08 to 0.3 |

## `brakes`

| Field | Possible (error outside) | Usual for road cars (warning outside) |
|---|---|---|
| `disc_diameter_mm` | 50 to 600 | 200 to 420 |
| `max_torque_nm` | 0 to 50000 | 500 to 8000 |

## `steering`

| Field | Possible (error outside) | Usual for road cars (warning outside) |
|---|---|---|
| `ratio` | 1 to 40 | 10 to 20 |
| `lock_to_lock_turns` | 0.2 to 10 | 1.5 to 4 |

## `body`

| Field | Possible (error outside) | Usual for road cars (warning outside) |
|---|---|---|
| `roll_inertia_kgm2` | 1 to 1000000 | 150 to 2000 |
| `pitch_inertia_kgm2` | 1 to 1000000 | 500 to 8000 |
| `mass_kg` | 10 to 100000 | 500 to 3500 |
| `front_weight_share` | 0.01 to 0.99 | 0.35 to 0.65 |
| `cg_height_m` | 0.01 to 5 | 0.25 to 0.8 |
| `wheelbase_m` | 0.3 to 20 | 2 to 3.5 |
| `track_front_m` | 0.3 to 5 | 1.2 to 1.8 |
| `track_rear_m` | 0.3 to 5 | 1.2 to 1.8 |
| `length_m` | 0.5 to 30 | 3 to 5.5 |
| `width_m` | 0.3 to 6 | 1.5 to 2.1 |
| `height_m` | 0.3 to 6 | 1 to 2 |
| `yaw_inertia_kgm2` | 1 to 1000000 | 500 to 8000 |

## `aero`

| Field | Possible (error outside) | Usual for road cars (warning outside) |
|---|---|---|
| `drag_coefficient` | 0.01 to 2.5 | 0.2 to 0.5 |
| `frontal_area_m2` | 0.1 to 20 | 1.6 to 3 |
| `lift_area_front_m2` | -20 to 5 | -1.5 to 0.5 |
| `lift_area_rear_m2` | -20 to 5 | -1.5 to 0.5 |
| `ride_height_m` | 0.005 to 0.5 | 0.02 to 0.2 |
| `ride_height_gain` | 0 to 3 | 0 to 1.5 |

## `exhaust`

| Field | Possible (error outside) | Usual for road cars (warning outside) |
|---|---|---|
| `mass_kg` | 0.5 to 200 | 5 to 40 |
| `torque_scale` | 0.5 to 1.3 | 0.9 to 1.08 |
| `sound.loudness` | 0.2 to 4 | same |
| `sound.muffling` | 0 to 1 | same |
| `sound.resonance_hz` | 20 to 400 | same |
| `sound.crackle` | 0 to 1 | same |

