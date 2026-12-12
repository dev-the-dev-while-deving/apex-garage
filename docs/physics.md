# Physics engine

`crates/sim` (`apex-sim`) is the vehicle physics engine. It turns a vehicle spec (see `docs/spec-format.md`)
into a simulated vehicle, steps it at a fixed rate, and accounts for every joule. It has no graphics and no
browser code, so the same engine runs in the browser (WebAssembly, in a Web Worker), on a future multiplayer
server, and in tests.

How well it matches the real car: `docs/validation.md`.

## Using it

```rust
use apex_sim::{Controls, Mode, World};

let spec = apex_spec::parse_vehicle(&std::fs::read_to_string("vehicles/mx5-nd2.json")?)?;
let mut world = World::default(); // flat asphalt, sea-level air
let car = world.add_spec(&spec, Mode::Fun, 0.0, 0.0, 0.0)?;

// Every frame:
world.set_controls(car, Controls { throttle: 1.0, steer: 0.2, ..Default::default() });
world.step(frame_seconds);                 // runs as many fixed 1 ms substeps as are due
let t = world.vehicle(car).telemetry();    // speed, rpm, gear, g-forces, per-wheel loads and slip, energy
```

## Layers

| Module | What it does | How later releases extend it |
|---|---|---|
| `world` | Owns the ground, air and vehicles. Fixed 1 ms substeps with an accumulator, so results are the same at any frame rate and on any machine. | Multiplayer runs the same `World` on the server; replays store only controls. |
| `ground` | `trait Ground { fn sample(x, y) -> GroundHit }`: height, normal and surface (grip, rolling resistance). `FlatGround`, `HeightFnGround` and `TrackGround` (asphalt, kerbs, grass and hills laid out from a track file by `apex_spec::Terrain`) included. On hills the suspension rays meet the sloped ground, so grade, crests (lighter) and compressions (heavier) come from the same model as everything else; gravity's work shows in the energy books as potential energy. | Track meshes and heightfields from the track editor implement `Ground`. Wet or dirty surfaces are new `Surface` values. |
| `rigid` | 6-degree-of-freedom rigid body, semi-implicit Euler. | Shared by any vehicle kind. |
| `params` | Converts a spec into the numbers the physics reads. Sandbox mode edits these live. | A new component type in the spec gets a params struct here. |
| `vehicle` | The car: suspension, tyres, powertrain, brakes, steering, aero, assists. | See "Adding to the model" below. |
| `tyre` | Magic-formula tyre with load sensitivity, a friction ellipse for combined slip, separate cornering and braking/traction grip, relaxation lengths, and camber thrust. | Pressure and aligning torque behind the same `forces` call. |
| `condition` | Per-tyre tread temperature (slip heating and air cooling around an 85 °C optimum), progressive tread wear, lock-up flat spots, brake disc temperature, contact damage, and fuel remaining (off in stock validation runs; enabled in races and Endless). | Carcass temperature layers and pit-stop tyre changes. |
| `powertrain` | Engine (including first-order turbo lag via `boost_share` and `spool_s`), clutch and gearbox state. | Electric motors and hybrids become another power source feeding the same clutch/gearbox interface. |
| `energy` | The energy ledger. | New loss types are new fields; the balance check catches any that are missed. |
| `mode` | Realistic, Fun and Sandbox, and the assists each turns on. | New modes are new `ModeSettings`. |
| `validation` | Robot-driver test runs and the report. | New reference metrics in the spec get a test run here. |

## The model, each substep

1. **Steering.** The road-wheel angle follows the input at up to 3 rad/s. Ackermann geometry steers the inside wheel more. Fun mode's grip-aware steering caps the lock at speed so the front tyres run at most 1.15 times their peak slip angle (below).
2. **Suspension.** Each corner is ray-cast down to the ground. The spring, separate bump and rebound damping, the anti-roll bar (on the left/right compression difference) and a bump stop at full travel give the strut force. The suspension geometry adds the share of the tyre forces the links carry straight into the body (below). The ground pushes back along its normal, which is what a massless wheel on a linkage passes to the body.
3. **Assists.** ABS, traction control and stability control (Fun mode) adjust brake and throttle.
4. **Powertrain.** Engine torque comes from the full-throttle curve and an engine-braking friction model. The clutch is either locked, where the engine's inertia joins the driven wheels, or slipping, where it transmits up to its capacity with the torque following the slip direction. The gearbox and final drive apply their efficiency. The differential is open, limited-slip or locked.
5. **Wheels.** Slip comes from each tyre's deflection state (relaxation lengths, below), and camber adds to the slip angle. Each wheel's spin is solved implicitly against the tyre's slip stiffness, with drive, rolling resistance and the brake (a friction brake that can hold the wheel but never reverse it) all in the same solve. This keeps stiff tyres stable at 1 ms. The tyre force is limited by the friction ellipse.
6. **Body.** Gravity, ground reactions, tyre forces at the contact patches, aero drag and per-axle lift move the body. With ground effect (below), each axle's lift follows its ride height. If the body itself reaches the ground (rolled over, or landing nose first), the corners of its box, at the centre of gravity's height and at the roof, are pushed back out with a stiff spring and damper and slide with friction (both estimated); that work is booked as `body_ground_j`.
7. **Energy.** Every flow is booked (below).

Conventions: z up; the body frame has x forward, y left, origin at the centre of gravity; SI units; wheel order FL, FR, RL, RR; steering +1 is full left.

## Tyres: relaxation length

A real tyre's force doesn't follow slip instantly: the tread has to deform first, which takes a short distance
of rolling, the relaxation length (about 0.15 m along, 0.4 m sideways on a road tyre). Each tyre carries its
deflection along and sideways. Each substep the deflection grows with the slip speed and relaxes in
proportion to the rolling speed over the relaxation length:

    du/dt = slip speed - |v| u / sigma,    slip = u / sigma

At speed this is the familiar steady-state slip after a lag of sigma / |v| (5 ms at 30 m/s). At standstill the
deflection behaves as a spring, so a car with its brakes on holds still on a slope instead of creeping. Below
1.5 m/s a damping term on the rate of deflection calms that spring, fading to nothing at 1.5 m/s and with no
effect in steady rolling. The deflection is capped at the peak-force slip (or the actual sliding slip at speed),
so a sliding tyre doesn't wind up a spring it could never hold. The spin solve stays implicit: the
longitudinal slip is linear in the new wheel speed.

Driver assists and the robot driver read the wheel-speed slip, (wheel speed - ground speed) / ground speed, as
real wheel-speed sensors do, because it reacts at once while the tyre's own slip lags.

## Suspension geometry

Each axle can give a roll centre height, anti-dive or anti-squat, static camber and how much of the body's roll
the wheels lean with (`docs/spec-format.md`).

- **Roll centre.** The links pass cornering force into the body at the roll centre, not at the ground. The
  model adds, at each corner, a vertical force of `-side x Fy x h_rc / (track / 2)`. Summed over an axle this
  cancels `h_rc x Fy` of the roll moment (less roll for a higher roll centre) and lifts the body when the
  outside tyre works harder (jacking).
- **Anti-dive and anti-squat.** Braking force at the front and driving force at the rear push up through the
  links by `Fx x tan(theta)`, with `tan(theta) = anti_pitch_pct / 100 x cg_height / wheelbase`. 100% means the
  links carry all of that axle's pitch load transfer.
- **Camber.** Each wheel's lean is its static camber plus `roll_camber` times the body's roll. Lean acts like
  extra slip angle, scaled by the tyre's camber stiffness ratio (camber thrust), so negative camber on the
  loaded outside wheel adds grip in a corner.

The geometric forces use the previous substep's tyre forces. By virtual work, a geometric force times the
suspension speed equals the work the tyre force does as the links scrub the contact patch, so it is booked with
the tyres and the energy books still close.

The validation report gives the results: body roll per g, the understeer gradient, squat when launching and dive
when braking.

## Aero: ground effect

A car whose floor and wings work close to the ground (the F1 car) gives a static `ride_height_m` and a
`ride_height_gain`. Each axle's ride height is measured from its suspension compression: as downforce squashes
the car, the floor gets closer to the ground and makes more downforce, by `1 + gain x (share of ride height
lost)`. Below 30% of the static height the floor stalls and downforce falls away, which is what makes real
ground-effect cars bounce (porpoising) on soft springs. Stiff springs, as on the real cars, keep it in check.

Lift does work only while the body rises or settles. That work is booked as `aero_lift_j` so the energy books
still close; over a run it is close to zero.

## Energy accounting

The ledger records fuel burned, crank work, and these losses: clutch slip, gearbox and differential, tyre slip,
rolling resistance, aero drag, work against aero lift, brakes and dampers, plus `contact_j`, the energy a
car-to-car contact (`contact.rs`) added or took away. The vehicle's mechanical energy is motion (including the
spinning wheels and engine), height, and energy stored in springs and anti-roll bars. It must change by exactly
crank work minus losses. `Vehicle::energy_balance_error` reports the difference. The validation runs close
within 0.02%, and the tests fail above 0.5%.

The bookkeeping is written to be exact for the integrator: each wheel's work uses the same mid-step speed the
integrator uses, and the brake's share is whatever remains, which is precisely the brake's work. This matters
for the long-term goal. When a player claims a part saves energy, the books have to prove it.

Fuel use comes from an indicated efficiency chosen so that brake efficiency at full load and peak torque equals
the engine's `peak_efficiency`. Part throttle loses some efficiency to pumping, and fuel is cut on a closed
throttle above idle.

## Grip-aware steering (Fun mode)

A keyboard or a touch screen can only ask for full lock or none, and full lock at speed scrubs the front tyres
far past their grip. Fun mode used to divide the lock by `1 + (speed / 25 m/s)^2` and add 15% grip to make up
for it. It now works out where the front axle is heading, `atan((v_lat + a x yaw rate) / v_long)` with `a` the
distance from the centre of gravity to the front axle, and caps the road-wheel angle within 1.15 times the
front tyres' peak slip angle of that heading. A full press then asks for the most cornering the tyres can give
at any speed, downforce or wetness. The cap only ever reduces what the driver asked for, so the car never steers
itself, and because it is centred on the heading, a counter-steer to catch a slide still works. Grip is as
specified in every mode.

## Brakes: temperature

Each brake disc carries a temperature. Its brake work heats it (all of it, as booked in the energy ledger), and
the air cools it at a conductance that grows with speed. A disc bites fully in its working range and less outside
it. All values are estimates:

| Disc | Heat capacity | Cooling | Bite cold (25 °C) | Full bite | Faded |
|---|---|---|---|---|---|
| Iron (road cars, the default) | 4.5 kJ/K | 4 + 1.6 x speed W/K | 0.92 | 150 to 550 °C | 0.6 at 800 °C |
| Carbon (`"disc_material": "carbon"`) | 2.0 kJ/K | 10 + 5 x speed W/K | 0.7 | 400 to 1,000 °C | 0.7 at 1,200 °C |

Real cold carbon bites worse than 0.7; the floor keeps a cold first stop safe. A 300 to 80 km/h stop takes an F1
front disc from cold to about 500 °C, and ten seconds at 250 km/h cools it by several hundred degrees. Brake heat
is on in races and Endless, and off in the validation runs.

## Slipstream

`Vehicle::slipstream` is the share of aero drag the air ahead takes away, up to 0.6. Whoever knows where the
other vehicles are sets it each frame; in Endless, the road's traffic does (`apex-web-sim`'s `Traffic::slipstream`).
Each vehicle going the same way leaves a wake that takes `share x exp(-gap / reach) x lined-up` of the drag,
where `gap` is from its tail to the car's nose and `lined-up` is 1 within its width, fading to 0 a metre beyond.
Wakes overlap as `1 - product of (1 - each)`. Estimated shares and reaches: lorry 0.5 over 28 m, bus 0.5 over 30 m,
van 0.35 over 16 m, hatchback 0.25 over 12 m, auto-rickshaw 0.12 over 7 m. The drag force itself is reduced, so the
energy books see the saving.

## Hybrid: motor-generator and store

An engine with `hybrid` (the F1's MGU-K) has a motor on the crank. The torque curve includes the motor's share,
which is `motor_kw` over crank speed, held to half the curve at low revs. The motor gives that share only while the
store can pay for it. The store is `store_mj`, refilled live by `exhaust_recovery_kw` at full throttle (the
MGU-H). With the store empty, the car has its combustion engine alone. Fuel pays only for the combustion share.
Under braking, with the throttle shut and a gear in, the motor runs as a generator up to the same power, into
the store. Brake by wire takes its pull off the driven wheels' brakes, so the pedal stops the car the same
whatever the store is doing. The ledger keeps `electric_j` (store to crank) and `harvest_j` (crank to store).
Both are inside `crank_work_j`, so the mechanical balance is unchanged. The store's losses (`efficiency` each
way) happen outside the mechanical books. The endless road has no laps, so the rules' 2 MJ a lap harvest limit
is not applied.

## Wet roads: aquaplaning

Wetness up to 0.5 is a film of water: grip falls with wetness, as `Environment::wet_grip`. Above 0.5 water
stands on the road, and the tyres also aquaplane: grip loses `standing x 0.5 x x^2 / (1 + x^2)`, where x is the
car's speed over the tyre's aquaplaning speed. That speed is 90 km/h for a slick (Horne's formula at about
200 kPa) plus 12 km/h per mm of `tread_depth_mm` (default 6 mm). The loss is capped at half, so a car on slicks
in a downpour stays drivable if it slows down. All these constants are estimates.

## Car-to-car contact

`contact::collide` treats each car's footprint as a rectangle round its centre of gravity (body length and width
from the spec) and finds the shallowest overlap by separating axes. One impulse along the contact normal stops the
cars closing with a bounce of 0.2, a friction impulse across it (0.35 of the push) slows the rubbing, and the cars
are moved apart by most of the overlap. The result is a `Kick` per car, a pure function of the two states, so the
online referee and each browser apply identical changes. `Vehicle::apply_kick` books the change in motion and
height in `contact_j`. Offline there is only the ghost, which never collides.

## Modes

| Mode | Grip | Assists |
|---|---|---|
| Realistic | As specified | None. Automatic clutch only if the driver doesn't use the clutch pedal. |
| Fun | As specified | ABS, traction control, stability control, automatic gears, grip-aware steering. |
| Sandbox | As specified | Starts like Realistic. Any parameter (`Vehicle::params`) or assist (`Vehicle::settings`) can be changed live. |

The automatic clutch works like an automated manual. It holds the engine near peak-torque rpm while pulling
away and matches revs after a gear change. It takes about a quarter of a second to close, and with traction
control on it eases off while the wheels spin.

## Validation

`cargo run --release -p apex-sim --bin apex-physics-report -- vehicles/*.json > docs/validation.md`

A robot driver runs each test in Realistic mode:

- **Acceleration.** Holds the engine above peak-torque rpm and feeds the clutch in as fast as the tyres allow, aiming for 90% of peak slip. It then holds throttle at 90% of peak slip, shifts 100 rpm below the redline and matches revs as the clutch closes. 0-60 mph and quarter-mile times use a 1-foot rollout, as US magazines do. 0-100 km/h is timed from first movement, as manufacturers quote it. Top speed is the highest speed reached.
- **Braking.** From 100 km/h, threshold braking that holds the front tyres at 90% of peak slip.
- **Cornering.** Holds 60 km/h in second gear while winding on steering slowly. It reports the highest one-second average lateral acceleration before the rear slides.
- **Drive cycle** (`crates/sim/src/cycle.rs`). Follows the NEDC speed trace (UNECE R83: four urban cycles and one extra-urban, 1,180 s, 11 km) on flat ground. It looks half a second ahead, shifts up as soon as the next gear keeps the engine 1,300 rpm above idle, coasts with the fuel cut when ahead of the trace, and brakes only when coasting is not enough. It follows the trace to about 0.3 km/h RMS. Fuel per 100 km is compared with the manufacturer's NEDC combined figure where the vehicle file has one. Engine stop/start is not modelled, so cars that have it use a little more fuel at idle than their published figure. The garage and the share hub's efficiency board use the same run.

## Model assumptions not yet in the spec

These live in code and should become spec fields when a car needs different values:

- Engine friction: 10 Nm plus 3.5 Nm per 1000 rpm for a 2-litre engine, scaled by the engine's `displacement_l` (a rotary's doubled, as it sweeps its volume every shaft turn). Without a displacement it scales by peak torque at 100 Nm per litre.
- Clutch capacity: 1.6 times peak engine torque.
- Bump stops: 20 times the spring rate.
- Steering speed: 3 rad/s at the road wheels.
- The handbrake acts on the rear wheels at twice the rear foot-brake torque.
- Stability control model: a yaw-rate reference from the bicycle model with an understeer gradient.

## Known limitations

- **Wheel and unsprung mass.** Wheels are massless apart from spin inertia, and their mass is part of the body. Wheel hop isn't modelled.
- **Suspension geometry.** Roll centres, anti-dive and anti-squat are fixed values, not worked out from link positions, so they don't move as the suspension travels. Camber follows body roll linearly; bump camber, toe change and bump steer aren't modelled.
- **Tyres.** Tread temperature, progressive wear and lock-up flat spots are modelled in `condition.rs` (active in races, kept off in stock validation runs so reference runs measure fresh tyres at working temperature). Tyre pressure, separate carcass/surface temperature layers, and self-aligning torque are not modelled yet, and camber adds thrust without changing peak grip.
- **Aero & rolling resistance.** Rolling resistance rises quadratically with speed (`ROLLING_SPEED_COEFF = 1.5e-4`), but does not yet depend on tyre pressure or temperature. Aero has no yaw sensitivity.
- **Engine.** First-order turbo lag (`boost_share` and rpm-scaled `spool_s`) is modelled for turbocharged engines and upgrades. There is no engine thermal/cooling model yet, and fuel use still scales a single efficiency map shape rather than a full 2D BSFC map.
- **Hybrid.** The MGU-K has a store and recovers energy under braking (see "Hybrid" above), but there is no
  per-lap deployment strategy and the MGU-H is a fixed charge rate, not a model of the turbo.
- **Aero.** Downforce is split between the axles in fixed shares, with no pitch sensitivity beyond each axle's
  own ride height, and no DRS.

## Adding to the model

1. Add the component, or its new field, to `crates/spec` with provenance and validator ranges.
2. Turn it into parameters in `params.rs`.
3. Use it in `vehicle.rs` and book any energy it adds or removes in the ledger. The energy tests then prove nothing leaks.
4. If the real world has a figure for it, add a reference metric and a robot-driver run in `validation.rs`.
5. Regenerate `docs/validation.md`.
