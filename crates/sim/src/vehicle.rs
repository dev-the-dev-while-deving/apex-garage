//! A vehicle: a rigid body on four suspended wheels, driven by a powertrain.
//!
//! Each substep:
//! 1. Steering, assists and the automatic gearbox read the controls.
//! 2. Each wheel's suspension is ray-cast against the ground: springs, dampers, anti-roll bars and bump stops give its load.
//! 3. The powertrain (engine, clutch, gearbox, differential) gives drive torque to the driven wheels.
//! 4. Each wheel spins up or down under drive, brake, rolling resistance and tyre force, integrated
//!    semi-implicitly so stiff tyres stay stable at a 1 ms step.
//! 5. Tyre, suspension, aero and gravity forces move the body.
//! 6. Every energy flow is booked in the [`EnergyLedger`].

use apex_spec::{Axle, DiffKind, Vehicle as Spec};
use glam::{DQuat, DVec3};

use crate::controls::Controls;
use crate::energy::EnergyLedger;
use crate::ground::{Ground, Surface};
use crate::mode::{Mode, ModeSettings};
use crate::params::{ParamsError, VehicleParams};
use crate::powertrain::{omega_to_rpm, PowertrainState};
use crate::rigid::RigidBody;
use crate::telemetry::{Telemetry, WheelTelemetry};
use crate::tyre::{slip_step, Deflection};
use crate::world::Environment;

/// Bump stops are this many times stiffer than the spring.
const BUMP_STOP_FACTOR: f64 = 20.0;
/// Fastest the automatic clutch engages or releases, per second.
const AUTO_CLUTCH_RATE: f64 = 4.0;
/// Steering wheel speed limit at the road wheels, rad/s.
const STEER_RATE: f64 = 3.0;
/// Quadratic speed growth of tyre rolling resistance, s²/m²: c_rr(v) = c_rr0 * (1 + k * v²).
/// Models carcass hysteresis and standing-wave losses rising with speed (Gillespie, Fundamentals of Vehicle Dynamics).
const ROLLING_SPEED_COEFF: f64 = 1.5e-4;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct WheelState {
    /// Spin speed, rad/s.
    pub omega: f64,
    /// Suspension compression from full droop, m.
    pub compression: f64,
    pub compression_rate: f64,
    pub contact: bool,
    /// Load normal to the ground, N.
    pub load: f64,
    /// The tyre's slip ratio (from its deflection state; what makes the force).
    pub slip_ratio: f64,
    /// Wheel-speed slip, (wheel speed - ground speed) / ground speed, as wheel-speed sensors measure it. Assists
    /// and the test driver read this one: it reacts instantly, while the tyre's own slip lags by its relaxation.
    pub wheel_slip: f64,
    pub slip_angle: f64,
    pub fx: f64,
    pub fy: f64,
    /// Road-wheel steering angle, rad.
    pub steer: f64,
    /// Anti-lock brake modulation, 0 to 1.
    pub abs_scale: f64,
    /// Tyre deflection state for the relaxation-length model.
    pub deflection: Deflection,
}

#[derive(Clone, Debug)]
pub struct Vehicle {
    pub params: VehicleParams,
    pub mode: Mode,
    pub settings: ModeSettings,
    pub body: RigidBody,
    /// FL, FR, RL, RR.
    pub wheels: [WheelState; 4],
    pub powertrain: PowertrainState,
    pub controls: Controls,
    pub energy: EnergyLedger,
    /// Tyre temperature and wear, damage and fuel (all off unless a race switches them on).
    pub condition: crate::condition::Condition,
    /// Share of aero drag the air ahead takes away: 0 in clean air, up to about 0.5 tucked in behind a truck.
    /// Set each frame by whoever knows where the other vehicles are (see `apex-web-sim`'s traffic).
    pub slipstream: f64,
    /// Deepest water standing over the ground under a wheel, m (0 on dry land).
    pub water_depth: f64,
    /// The engine's air intake is under water: it has stopped and will not run until the car is out.
    pub drowned: bool,
    water: WaterCache,
    steer_angle: f64,
    tc_scale: f64,
    accel: DVec3,
    time: f64,
    energy_start: f64,
    pending_shift: i32,
}

impl Vehicle {
    pub fn new(params: VehicleParams, mode: Mode) -> Self {
        let body = RigidBody::new(params.mass, params.inertia);
        let mut powertrain = PowertrainState::new(params.engine.idle_rpm);
        powertrain.store_j = params.engine.hybrid.as_ref().map_or(0.0, |h| h.store_j);
        let wheels = std::array::from_fn(|_| WheelState {
            abs_scale: 1.0,
            ..Default::default()
        });
        Self {
            params,
            mode,
            settings: mode.settings(),
            body,
            wheels,
            powertrain,
            controls: Controls::default(),
            energy: EnergyLedger::default(),
            condition: Default::default(),
            slipstream: 0.0,
            water_depth: 0.0,
            drowned: false,
            water: WaterCache::default(),
            steer_angle: 0.0,
            tc_scale: 1.0,
            accel: DVec3::ZERO,
            time: 0.0,
            energy_start: 0.0,
            pending_shift: 0,
        }
    }

    pub fn from_spec(spec: &Spec, mode: Mode) -> Result<Self, ParamsError> {
        Ok(Self::new(VehicleParams::from_spec(spec)?, mode))
    }

    /// Switch mode. Sandbox keeps any settings already changed.
    pub fn set_mode(&mut self, mode: Mode) {
        self.mode = mode;
        self.settings = mode.settings();
    }

    /// Put the vehicle at rest on the ground at `(x, y)`, facing `heading` radians from the x axis.
    pub fn place(&mut self, ground: &dyn Ground, env: &Environment, x: f64, y: f64, heading: f64) {
        let hit = ground.sample(x, y);
        self.place_on(env, x, y, hit.height, hit.normal, heading);
    }

    /// [`Vehicle::place`] on the ground at height `h`: where one road crosses another, the one it is placed on.
    pub fn place_at(
        &mut self,
        ground: &dyn Ground,
        env: &Environment,
        x: f64,
        y: f64,
        z: f64,
        heading: f64,
    ) {
        let hit = ground.sample_at(x, y, z + 0.5);
        self.place_on(env, x, y, hit.height, hit.normal, heading);
    }

    /// Put the car at rest on ground of height `h` and surface normal `n` at `(x, y)`: square to the ground (on a
    /// grade or a banked road it leans with it, so all four tyres touch at once), facing `heading`.
    fn place_on(&mut self, env: &Environment, x: f64, y: f64, h: f64, n: DVec3, heading: f64) {
        let n = if n.is_finite() && n.z > 0.5 {
            n.normalize()
        } else {
            DVec3::Z
        };
        let flat = DVec3::new(heading.cos(), heading.sin(), 0.0);
        let fwd = (flat - n * flat.dot(n)).normalize();
        let rot = DQuat::from_mat3(&glam::DMat3::from_cols(fwd, n.cross(fwd), n));
        self.body.pos = DVec3::new(x, y, h) + n * self.params.cg_height;
        self.body.rot = rot.normalize();
        self.body.vel = DVec3::ZERO;
        self.body.ang_vel = DVec3::ZERO;
        for (w, c) in self.wheels.iter_mut().zip(&self.params.corners) {
            // The mount sits `rest_length` above the wheel centre, so the spring is at static compression.
            let rest_length = c.mount.z + self.params.cg_height - c.tyre.radius;
            *w = WheelState {
                compression: c.suspension.travel - rest_length,
                contact: true,
                abs_scale: 1.0,
                ..Default::default()
            };
        }
        self.powertrain = PowertrainState::new(self.params.engine.idle_rpm);
        self.powertrain.store_j = self
            .params
            .engine
            .hybrid
            .as_ref()
            .map_or(0.0, |h| h.store_j);
        self.steer_angle = 0.0;
        self.tc_scale = 1.0;
        self.pending_shift = 0;
        self.water = WaterCache::default();
        self.water_depth = 0.0;
        self.drowned = false;
        self.reset_energy(env);
    }

    /// Let a just-placed car sink onto its springs where it stands, brakes on, then leave it completely still.
    /// Placing alone sets each spring to its static length on level ground, which a real car's weight, its
    /// downforce-stiff springs and a sloped road all disagree with: dropped like that it hops, rocks and (on a
    /// steep grade) can tip over. About `secs` of physics runs here with the car held in place, so the first
    /// frame the player sees is the settled car.
    pub fn settle(&mut self, ground: &dyn Ground, env: &Environment, secs: f64) {
        const DT: f64 = 0.001;
        let (x, y) = (self.body.pos.x, self.body.pos.y);
        let controls = self.controls;
        self.controls = Controls {
            brake: 1.0,
            handbrake: 1.0,
            ..Default::default()
        };
        let steps = (secs / DT).round() as usize;
        for i in 0..steps {
            self.substep(DT, ground, env);
            // Only up and down and tipping onto the springs: held where it was put, and calmed as it goes.
            self.body.pos.x = x;
            self.body.pos.y = y;
            self.body.vel.x = 0.0;
            self.body.vel.y = 0.0;
            let calm = if i * 2 < steps { 0.995 } else { 0.98 };
            self.body.vel.z *= calm;
            self.body.ang_vel *= calm;
            if !(self.body.pos.is_finite() && self.body.rot.is_finite()) {
                break;
            }
        }
        self.body.vel = DVec3::ZERO;
        self.body.ang_vel = DVec3::ZERO;
        for w in &mut self.wheels {
            w.omega = 0.0;
            w.compression_rate = 0.0;
            w.slip_ratio = 0.0;
            w.wheel_slip = 0.0;
            w.slip_angle = 0.0;
            w.fx = 0.0;
            w.fy = 0.0;
            w.deflection = Default::default();
        }
        self.controls = controls;
        self.powertrain = PowertrainState::new(self.params.engine.idle_rpm);
        self.powertrain.store_j = self
            .params
            .engine
            .hybrid
            .as_ref()
            .map_or(0.0, |h| h.store_j);
        self.steer_angle = 0.0;
        self.tc_scale = 1.0;
        self.pending_shift = 0;
        self.reset_energy(env);
    }

    /// Start the vehicle rolling straight ahead at `speed` m/s in `gear`, wheels turning freely and the clutch
    /// locked if the engine would be above idle. Used by test runs that start at speed.
    pub fn set_rolling(&mut self, env: &Environment, speed: f64, gear: i32) {
        self.body.vel = self.forward() * speed;
        self.body.ang_vel = DVec3::ZERO;
        for (w, c) in self.wheels.iter_mut().zip(&self.params.corners) {
            w.omega = speed / c.tyre.radius;
        }
        let tr = &self.params.transmission;
        let pt = &mut self.powertrain;
        pt.gear = gear;
        pt.target_gear = gear;
        pt.shift_timer = 0.0;
        let driven_r = self
            .params
            .corners
            .iter()
            .find(|c| c.driven)
            .map_or(0.3, |c| c.tyre.radius);
        let omega_in = tr.ratio(gear) * speed / driven_r;
        let idle = crate::powertrain::rpm_to_omega(self.params.engine.idle_rpm);
        pt.clutch_locked = omega_in > idle;
        pt.engine_omega = if pt.clutch_locked { omega_in } else { idle };
        self.reset_energy(env);
    }

    /// Clear the ledger and take the current state as the energy reference.
    pub fn reset_energy(&mut self, env: &Environment) {
        self.energy = EnergyLedger::default();
        self.energy_start = self.mechanical_energy(env);
    }

    /// Set the driver's controls. Shift requests are applied once.
    pub fn set_controls(&mut self, c: Controls) {
        let c = c.sanitized();
        if c.shift_up {
            self.pending_shift = 1;
        } else if c.shift_down {
            self.pending_shift = -1;
        }
        self.controls = Controls {
            shift_up: false,
            shift_down: false,
            ..c
        };
    }

    /// Gearbox input speed in rpm: what the engine would turn at with the clutch locked in the current gear.
    pub fn gearbox_input_rpm(&self) -> f64 {
        let mut sum = 0.0;
        let mut count = 0usize;
        for (c, w) in self.params.corners.iter().zip(&self.wheels) {
            if c.driven {
                sum += w.omega;
                count += 1;
            }
        }
        let avg = if count == 0 { 0.0 } else { sum / count as f64 };
        omega_to_rpm(self.params.transmission.ratio(self.powertrain.gear) * avg)
    }

    /// Whether traction control is cutting engine power right now.
    pub fn traction_control_active(&self) -> bool {
        self.tc_scale < 0.99
    }

    pub fn forward(&self) -> DVec3 {
        self.body.rot * DVec3::X
    }

    /// Body pitch (nose up positive) and roll (left side up positive), degrees, against the world's vertical.
    pub fn pitch_roll_deg(&self) -> (f64, f64) {
        let f = self.body.rot * DVec3::X;
        let l = self.body.rot * DVec3::Y;
        (
            f.z.clamp(-1.0, 1.0).asin().to_degrees(),
            l.z.clamp(-1.0, 1.0).asin().to_degrees(),
        )
    }

    pub fn up(&self) -> DVec3 {
        self.body.rot * DVec3::Z
    }

    /// Speed along the vehicle's forward axis, m/s.
    pub fn forward_speed(&self) -> f64 {
        self.body.vel.dot(self.forward())
    }

    pub fn speed(&self) -> f64 {
        self.body.vel.length()
    }

    /// Motion, height, spinning parts and stored spring energy, in joules.
    pub fn mechanical_energy(&self, env: &Environment) -> f64 {
        let p = &self.params;
        let mut e = self.body.kinetic_energy() + p.mass * env.gravity * self.body.pos.z;
        e += 0.5 * p.engine.inertia * self.powertrain.engine_omega.powi(2);
        for (w, c) in self.wheels.iter().zip(&p.corners) {
            e += 0.5 * c.wheel_inertia * w.omega.powi(2);
            if w.contact {
                let s = &c.suspension;
                e += 0.5 * s.spring * w.compression.powi(2);
                let over = (w.compression - s.travel).max(0.0);
                e += 0.5 * BUMP_STOP_FACTOR * s.spring * over.powi(2);
            }
        }
        for (l, r) in [(0, 1), (2, 3)] {
            if self.wheels[l].contact && self.wheels[r].contact {
                let d = self.wheels[l].compression - self.wheels[r].compression;
                e += 0.5 * p.corners[l].suspension.anti_roll * d * d;
            }
        }
        e
    }

    /// How far the books are from balancing: change in mechanical energy minus (crank work minus losses), in joules.
    /// Close to zero means energy is neither created nor lost unaccounted.
    pub fn energy_balance_error(&self, env: &Environment) -> f64 {
        let delta = self.mechanical_energy(env) - self.energy_start;
        delta - (self.energy.crank_work_j - self.energy.losses_j() + self.energy.contact_j)
    }

    /// Apply a contact with another car (see [`crate::contact`]), booking the work it does.
    pub fn apply_kick(&mut self, k: &crate::contact::Kick, env: &Environment) {
        let before = self.body.kinetic_energy() + self.params.mass * env.gravity * self.body.pos.z;
        self.body.pos += k.dpos;
        self.body.vel += k.dvel;
        self.body.ang_vel += k.dang;
        let after = self.body.kinetic_energy() + self.params.mass * env.gravity * self.body.pos.z;
        self.energy.contact_j += after - before;
    }

    /// One fixed physics step.
    pub fn substep(&mut self, dt: f64, ground: &dyn Ground, env: &Environment) {
        let p = &self.params;
        let s = self.settings;
        let c = self.controls;
        let up = self.up();
        let fwd = self.forward();
        let vx = self.body.vel.dot(fwd);
        let pos_before = self.body.pos;
        let vel_before = self.body.vel;
        let ang_vel_before = self.body.ang_vel;

        // --- Steering, with optional speed sensitivity and Ackermann geometry.
        let mut steer_cmd = c.steer;
        if s.speed_sensitive_steering {
            steer_cmd /= 1.0 + (vx.abs() / 25.0).powi(2);
        }
        let target = steer_cmd * p.max_steer + self.condition.steer_offset();
        self.steer_angle += (target - self.steer_angle).clamp(-STEER_RATE * dt, STEER_RATE * dt);
        let delta = self.steer_angle;
        for (i, cp) in p.corners.iter().enumerate() {
            self.wheels[i].steer = if !cp.steered || delta.abs() < 1e-6 {
                if cp.steered {
                    delta
                } else {
                    0.0
                }
            } else {
                let radius = p.wheelbase / delta.tan();
                (p.wheelbase / (radius - cp.side * cp.mount.y.abs())).atan()
            };
        }

        // --- Gear changes: driver requests and the automatic gearbox.
        let tr = &p.transmission;
        if self.pending_shift != 0 {
            let to = self.powertrain.gear + self.pending_shift;
            self.powertrain
                .request_shift(to, tr.top_gear(), tr.shift_time);
            self.pending_shift = 0;
        }
        if s.auto_shift && !self.powertrain.shifting() && self.powertrain.gear >= 1 {
            let g = self.powertrain.gear;
            // The revs the road speed asks for in this gear. Off the road the driven wheels leave the ground over
            // bumps and spin up to the limiter with the car going no faster: an upshift on the engine's revs then
            // only takes drive away, gear after gear. So shift up only when the road speed is near the limit too,
            // and shift down by the road speed when the clutch is slipping (the car stopped dead in a high gear,
            // say against a tree, would otherwise stay in that gear for good, stuck at full revs).
            let driven_r = p
                .corners
                .iter()
                .find(|c| c.driven)
                .map_or(0.3, |c| c.tyre.radius);
            let road_rpm = crate::powertrain::omega_to_rpm(
                tr.ratio(g) * self.forward_speed().max(0.0) / driven_r,
            );
            let rpm = if self.powertrain.clutch_locked {
                self.powertrain.rpm()
            } else {
                road_rpm
            };
            let limit = p.engine.redline_rpm - 150.0;
            if self.powertrain.clutch_locked
                && rpm > limit
                && road_rpm > 0.8 * limit
                && g < tr.top_gear()
            {
                self.powertrain
                    .request_shift(g + 1, tr.top_gear(), tr.shift_time);
            } else if g > 1 {
                let rpm = rpm.min(road_rpm);
                let lower_rpm = rpm * tr.ratio(g - 1) / tr.ratio(g);
                if rpm < p.engine.idle_rpm + 1500.0 && lower_rpm < p.engine.redline_rpm - 800.0 {
                    self.powertrain
                        .request_shift(g - 1, tr.top_gear(), tr.shift_time);
                }
            }
        }
        if self.powertrain.shifting() {
            self.powertrain.shift_timer -= dt;
            if self.powertrain.shift_timer <= 0.0 {
                self.powertrain.shift_timer = 0.0;
                self.powertrain.gear = self.powertrain.target_gear;
            }
        }

        // --- Suspension: ray-cast each corner.
        struct Contact {
            mount: DVec3,
            point: DVec3,
            normal: DVec3,
            n_up: f64,
            grip: f64,
            rolling: f64,
        }
        let mut contacts: [Option<Contact>; 4] = [None, None, None, None];
        // Aquaplaning goes with how fast the tyres meet the water.
        let speed = self.body.vel.length();
        // Rivers and lakes round the car, looked up again only once it has moved a little (slow to find).
        self.water.refresh(&self.body, p, ground);
        let mut depth = [0.0f64; 4];
        // Rain water standing on the road under each tyre, m (see Environment::film).
        let mut film = [0.0f64; 4];
        let mut strut = [0.0f64; 4];
        let mut damper_force = [0.0f64; 4];
        let mut max_wheel_ground_z = f64::NEG_INFINITY;
        let mut all_wheels_contact = true;
        let mut all_wheels_paved = true;
        for (i, cp) in p.corners.iter().enumerate() {
            let w = &mut self.wheels[i];
            let mount = self.body.to_world(cp.mount);
            let hit = ground.sample_at(mount.x, mount.y, mount.z);
            max_wheel_ground_z = max_wheel_ground_z.max(hit.height);
            all_wheels_paved &=
                hit.surface == Surface::ASPHALT || hit.surface == Surface::WET_ASPHALT;
            let n = hit.normal;
            let n_up = n.dot(up);
            let r = cp.tyre.radius;
            depth[i] = self.water.cols[i].map_or(0.0, |w| (w.level - hit.height).max(0.0));
            let length = if n_up > 0.2 {
                (n.dot(mount - DVec3::new(mount.x, mount.y, hit.height)) - r) / n_up
            } else {
                f64::INFINITY
            };
            let sp = &cp.suspension;
            if length < sp.travel {
                let comp = sp.travel - length;
                let rate = -n.dot(self.body.point_velocity(mount)) / n_up;
                w.contact = true;
                w.compression = comp;
                w.compression_rate = rate;
                let bump_stop = BUMP_STOP_FACTOR * sp.spring * (comp - sp.travel).max(0.0);
                let damp = if rate > 0.0 {
                    sp.bump * rate
                } else {
                    sp.rebound * rate
                };
                strut[i] = sp.spring * comp + bump_stop + damp;
                damper_force[i] = damp;
                let centre = mount - up * length;
                // Puddles only matter once water can stand (see Environment).
                let pool = if env.wetness > 0.3 {
                    ground.pool(mount.x, mount.y)
                } else {
                    1.0
                };
                film[i] = env.film(pool);
                contacts[i] = Some(Contact {
                    mount,
                    point: centre - n * r,
                    normal: n,
                    n_up,
                    grip: hit.surface.grip
                        * env.wet_grip(hit.surface.grip)
                        * (1.0 - env.aquaplane_loss_at(speed, p.corners[i].tyre.tread_mm, pool))
                        * ford_grip(depth[i], r),
                    rolling: hit.surface.rolling,
                });
            } else {
                w.contact = false;
                w.compression = 0.0;
                w.compression_rate = 0.0;
                all_wheels_contact = false;
            }
        }
        let clearance = BodyGroundClearance {
            max_wheel_ground_z,
            all_wheels_contact,
            all_wheels_paved,
        };
        for (l, r) in [(0usize, 1usize), (2, 3)] {
            if self.wheels[l].contact && self.wheels[r].contact {
                let f = p.corners[l].suspension.anti_roll
                    * (self.wheels[l].compression - self.wheels[r].compression);
                strut[l] += f;
                strut[r] -= f;
            }
        }
        // Suspension geometry: the links carry part of the tyre forces straight into the body. Cornering force
        // passes through the roll centre (less roll, and the outside wheel jacks the body up); braking force at
        // the front and driving force at the rear push up through the anti-dive and anti-squat geometry. Uses
        // the tyre forces from the last substep, in the body frame. By virtual work, this force times the
        // suspension speed is the work the tyre force does as the links scrub the contact patch, so it is booked
        // with the tyres.
        let mut geometry = [0.0f64; 4];
        for (i, cp) in p.corners.iter().enumerate() {
            let w = &self.wheels[i];
            if !w.contact {
                continue;
            }
            let (sin, cos) = w.steer.sin_cos();
            let fx_body = w.fx * cos - w.fy * sin;
            let fy_body = w.fx * sin + w.fy * cos;
            let sp = &cp.suspension;
            let half_track = cp.mount.y.abs().max(0.1);
            let lateral = -cp.side * fy_body * sp.roll_centre / half_track;
            let pitch = match cp.axle {
                Axle::Front => -fx_body * sp.anti_pitch_tan,
                Axle::Rear => fx_body * sp.anti_pitch_tan,
            };
            geometry[i] = lateral + pitch;
            strut[i] += geometry[i];
        }
        for i in 0..4 {
            // When an unloaded strut clamps to zero, trim the negative non-conservative forces by the
            // clamped amount so booked damper + geometry work matches the actual strut force applied.
            if strut[i] < 0.0 {
                let excess = -strut[i];
                let take_geom = (-geometry[i]).max(0.0).min(excess);
                geometry[i] += take_geom;
                damper_force[i] += excess - take_geom;
                strut[i] = 0.0;
            }
            // The wheel is massless and held sideways by its linkage, so the ground's normal reaction is
            // whatever balances the strut along its axis. Applying it along the ground normal (not the
            // strut axis) keeps it from doing work when the body pitches or rolls at speed.
            self.wheels[i].load = contacts[i].as_ref().map_or(0.0, |k| strut[i] / k.n_up);
        }

        // --- Assists that act on brakes and throttle.
        let peak_slip: [f64; 4] = std::array::from_fn(|i| p.corners[i].tyre.peak_slip());
        if s.abs {
            // Braking slip opposes travel direction: negative moving forward, positive in reverse.
            let dir = if vx < 0.0 { -1.0 } else { 1.0 };
            for (w, ps) in self.wheels.iter_mut().zip(peak_slip) {
                let brake_slip = -dir * w.wheel_slip;
                if c.brake > 0.0 && brake_slip > 1.3 * ps {
                    w.abs_scale = (w.abs_scale - 8.0 * dt).max(0.1);
                } else if brake_slip < 0.8 * ps {
                    w.abs_scale = (w.abs_scale + 8.0 * dt).min(1.0);
                }
            }
        } else {
            self.wheels.iter_mut().for_each(|w| w.abs_scale = 1.0);
        }
        let drive_slip = (0..4)
            .filter(|&i| p.corners[i].driven)
            .map(|i| self.wheels[i].wheel_slip / peak_slip[i])
            .fold(0.0, f64::max);
        if s.traction_control {
            let worst = drive_slip;
            // Cut engine torque fast when the driven wheels slip past their peak, restore it more gently.
            let rate = if worst > 1.0 { 25.0 } else { 3.0 };
            self.tc_scale =
                (self.tc_scale + dt * rate * (1.0 - worst).clamp(-1.0, 1.0)).clamp(0.05, 1.0);
        } else {
            self.tc_scale = 1.0;
        }
        let mut esc_brake = [0.0f64; 4];
        if s.stability_control && vx > 5.0 {
            let yaw_rate = self.body.ang_vel.dot(up);
            let reference = vx * delta.tan() / (p.wheelbase * (1.0 + 0.002 * vx * vx));
            let excess = yaw_rate.abs() - reference.abs();
            if excess > 0.1 {
                // Oversteer: brake the outside front wheel to pull the nose back.
                let outer = if yaw_rate > 0.0 { 1 } else { 0 };
                esc_brake[outer] =
                    ((excess - 0.1) * 4.0).min(1.0) * p.corners[outer].brake_torque * 0.6;
            }
        }

        // --- Powertrain: engine, clutch, gearbox, differential.
        let eng = &p.engine;
        let pt = &mut self.powertrain;
        let idle_omega = crate::powertrain::rpm_to_omega(eng.idle_rpm);
        let rpm = pt.rpm();
        let mut throttle = c.throttle * self.tc_scale * self.condition.power_scale();
        if pt.shifting() {
            throttle = 0.0;
        }
        if rpm < eng.idle_rpm {
            throttle = throttle.max(((eng.idle_rpm - rpm) / 300.0).clamp(0.0, 1.0) * 0.25);
        }
        if rpm > eng.redline_rpm {
            throttle = 0.0;
        }
        // A drowned intake: water instead of air, so the engine gets nothing to burn and stops.
        self.water_depth = depth.iter().copied().fold(0.0, f64::max);
        let intake = self
            .body
            .to_world(DVec3::Z * p.roof_above_cg * INTAKE_SHARE)
            .z;
        self.drowned = self.water.cols.iter().flatten().any(|w| w.level > intake);
        if self.drowned {
            throttle = 0.0;
        }
        let ratio = if pt.shifting() {
            0.0
        } else {
            tr.ratio(pt.gear)
        };
        let mut driven_buf = [0usize; 4];
        let mut n_driven = 0usize;
        for (i, cp) in p.corners.iter().enumerate() {
            if cp.driven {
                driven_buf[n_driven] = i;
                n_driven += 1;
            }
        }
        let driven = &driven_buf[..n_driven];
        let wheel_avg = if driven.is_empty() {
            0.0
        } else {
            driven.iter().map(|&i| self.wheels[i].omega).sum::<f64>() / driven.len() as f64
        };
        let omega_in = ratio * wheel_avg;
        let engagement = match c.clutch {
            Some(pedal) => {
                pt.auto_clutch = 1.0 - pedal;
                1.0 - pedal
            }
            None => {
                // Automatic clutch, as automated manuals work: hold the engine at a target speed (rising with
                // throttle up to peak-torque rpm) by slipping, and engage fully once the gearbox side catches up.
                let target =
                    eng.idle_rpm + throttle * (eng.peak_torque_rpm() - eng.idle_rpm).max(0.0);
                let in_rpm = omega_to_rpm(omega_in.abs());
                if pt.clutch_locked && in_rpm < eng.idle_rpm - 250.0 {
                    // The gearbox side has been dragged below idle (the wheels stopped dead, say against a wall):
                    // open up, as an automated manual's anti-stall does, so the engine keeps running.
                    pt.clutch_locked = false;
                    pt.auto_clutch = 0.0;
                }
                if pt.shifting() {
                    // Clutch held open while the gear changes.
                    pt.auto_clutch = 0.0;
                } else if pt.clutch_locked
                    || (in_rpm >= eng.idle_rpm + 250.0 && (rpm - in_rpm).abs() < 150.0)
                {
                    pt.auto_clutch = 1.0;
                } else if c.throttle > 0.02 || in_rpm > eng.idle_rpm + 250.0 {
                    // Pulling away, or rolling in gear: engage, slipping as needed to hold the target speed.
                    // Like a real actuator, it takes about a quarter of a second to go from open to closed.
                    // With traction control on, it eases off while the driven wheels spin, as launch control does.
                    let rate = if s.traction_control && drive_slip > 1.0 {
                        -AUTO_CLUTCH_RATE
                    } else if in_rpm > eng.idle_rpm + 250.0 {
                        // Already rolling in gear: close the clutch. The rev hold below keeps the engine just above
                        // the gearbox speed meanwhile, so waiting for the revs to reach the pull-away target would
                        // never end.
                        AUTO_CLUTCH_RATE
                    } else {
                        (6.0 * (rpm - target) / 1000.0).clamp(-AUTO_CLUTCH_RATE, AUTO_CLUTCH_RATE)
                    };
                    pt.auto_clutch = (pt.auto_clutch + dt * rate).clamp(0.0, 1.0);
                } else {
                    pt.auto_clutch = 0.0;
                }
                pt.auto_clutch
            }
        };
        pt.engagement = engagement;
        if c.clutch.is_none() && !pt.shifting() && ratio != 0.0 && engagement < 0.999 {
            let in_rpm = omega_to_rpm(omega_in.abs());
            if in_rpm > eng.idle_rpm + 250.0 && rpm > in_rpm + 500.0 {
                // Rolling with the automatic clutch slipping: hold the revs near the gearbox, as automated manuals do,
                // so the clutch closes without dumping the flywheel's energy into the tyres.
                throttle = throttle.min(((in_rpm + 500.0 - rpm) / 300.0 + 1.0).clamp(0.0, 1.0));
            }
        }
        pt.boost = eng.spool(pt.boost, throttle, rpm, dt);
        let boost = pt.boost;
        // Hybrid: the curve counts on the motor's share; it gives only what the store (and the exhaust recovering
        // energy live) can pay for, and under braking it runs as a generator into the store.
        let e_max = eng.electric_torque(rpm);
        let mut deploy = 0.0;
        let mut harvest = 0.0;
        if let Some(h) = &eng.hybrid {
            let omega = pt.engine_omega.max(idle_omega);
            let live = h.exhaust_w * throttle * dt;
            deploy = (throttle * e_max).min((pt.store_j + live) * h.efficiency / (omega * dt));
            let geared = ratio != 0.0 && engagement >= 0.999 && !driven.is_empty();
            if geared && throttle < 0.05 && c.brake > 0.05 {
                let room = (h.store_j - pt.store_j).max(0.0) / h.efficiency;
                harvest = (e_max * (2.0 * c.brake).min(1.0)).min(room / (omega * dt));
            }
        }
        let t_eng = eng.torque_on_boost(rpm, throttle, boost) - throttle * e_max + deploy - harvest;
        pt.effective_throttle = throttle;
        pt.engine_torque = t_eng;
        let capacity = engagement * tr.clutch_capacity;
        let connected = ratio != 0.0 && capacity > 0.0 && !driven.is_empty();
        if !connected || engagement < 0.999 || t_eng.abs() > capacity {
            pt.clutch_locked = false;
        }
        let engine_omega_before = pt.engine_omega;
        // Torque flowing into the gearbox, and the extra inertia the engine adds to each driven wheel when locked.
        let (t_flow, extra_inertia) = if connected && pt.clutch_locked {
            (t_eng, eng.inertia * ratio * ratio / driven.len() as f64)
        } else if connected {
            let slip = pt.engine_omega - omega_in;
            (capacity * (slip / 0.5).tanh(), 0.0)
        } else {
            (0.0, 0.0)
        };
        let t_wheels = if t_flow * omega_in >= 0.0 {
            ratio * t_flow * tr.efficiency
        } else {
            ratio * t_flow / tr.efficiency
        };
        // Brake by wire: the generator's pull on the driven wheels comes off their brakes, so the pedal stops the
        // car the same whatever the store is doing.
        let regen_brake = if driven.is_empty() {
            0.0
        } else {
            harvest * ratio.abs() / driven.len() as f64
        };
        let mut drive = [0.0f64; 4];
        if !driven.is_empty() {
            let share = t_wheels / driven.len() as f64;
            for &i in driven {
                drive[i] = share;
            }
            if driven.len() == 2 {
                let (l, r) = (driven[0], driven[1]);
                let dw = self.wheels[l].omega - self.wheels[r].omega;
                let i_min = p.corners[l].wheel_inertia.min(p.corners[r].wheel_inertia);
                let (coeff, limit) = match tr.diff {
                    DiffKind::Open => (0.0, 0.0),
                    DiffKind::LimitedSlip => (200.0, tr.diff_locking * t_wheels.abs() / 2.0 + 20.0),
                    DiffKind::Locked => (0.4 * i_min / dt, f64::INFINITY),
                };
                let diff_bias = (coeff * dw).clamp(-limit, limit);
                drive[l] -= diff_bias;
                drive[r] += diff_bias;
            }
        }

        // --- Wheels: spin dynamics and tyre forces.
        let mut tyre_force = [(0.0f64, 0.0f64); 4];
        let mut frames = [(DVec3::ZERO, DVec3::ZERO); 4];
        let mut wheel_mid = [0.0f64; 4];
        let mut slip_work = [0.0f64; 4];
        let mut roll_work = [0.0f64; 4];
        let mut slide = [0.0f64; 4];
        let mut brake_work = [0.0f64; 4];
        let fuel_before = self.energy.fuel_kg;
        for i in 0..4 {
            let cp = &p.corners[i];
            let w = &mut self.wheels[i];
            let r = cp.tyre.radius;
            let i_eff = cp.wheel_inertia + if cp.driven { extra_inertia } else { 0.0 };
            let a = dt / i_eff;
            let mut brake = c.brake * cp.brake_torque * w.abs_scale + esc_brake[i];
            if cp.axle == Axle::Rear {
                brake += c.handbrake * cp.brake_torque * 2.0;
            }
            brake *= self.condition.brake_scale(i, cp.disc);
            if cp.driven {
                brake = (brake - regen_brake).max(0.0);
            }
            let brakes_before = self.energy.brakes_j;
            let Some(k) = contacts[i].as_ref() else {
                // In the air: only drive and brake act.
                let new = brake_step(w.omega, a * drive[i], a * brake);
                wheel_mid[i] = 0.5 * (w.omega + new);
                self.energy.brakes_j +=
                    drive[i] * wheel_mid[i] * dt - 0.5 * i_eff * (new * new - w.omega * w.omega);
                brake_work[i] = self.energy.brakes_j - brakes_before;
                w.omega = new;
                w.fx = 0.0;
                w.fy = 0.0;
                w.slip_ratio = 0.0;
                w.wheel_slip = 0.0;
                w.slip_angle = 0.0;
                w.deflection = Deflection::default();
                continue;
            };
            let heading = self.body.rot * DVec3::new(w.steer.cos(), w.steer.sin(), 0.0);
            let proj = heading - k.normal * k.normal.dot(heading);
            let fallback = if k.normal.x.abs() < 0.9 {
                k.normal.cross(DVec3::X)
            } else {
                k.normal.cross(DVec3::Y)
            }
            .normalize_or(DVec3::X);
            let f = proj.normalize_or(fallback);
            let lat = k.normal.cross(f);
            frames[i] = (f, lat);
            let vc = self.body.point_velocity(k.point);
            let v_long = vc.dot(f);
            let v_lat = vc.dot(lat);
            let grip = k.grip * s.grip_scale * self.condition.grip(i);
            let load = w.load;
            // Relaxation-length slip: lateral is stepped explicitly; longitudinal is solved together with the
            // wheel spin below, so its slip is linear in the new spin: kappa = base + gain * (new * r - v_long).
            let lat_step = slip_step(w.deflection.lat, cp.tyre.relax_lat, v_long, dt);
            // Camber: the wheel's lean towards its left, from static camber plus the share of body roll the
            // suspension lets through. Leaning acts like extra slip angle (camber thrust).
            let body_left = self.body.rot * DVec3::Y;
            let roll_lean = -body_left.dot(k.normal).clamp(-1.0, 1.0).asin();
            let lean =
                cp.side * cp.suspension.static_camber + cp.suspension.roll_camber * roll_lean;
            let tan_alpha = lat_step.slip(v_lat) - cp.tyre.camber_ratio * lean;
            w.deflection.lat = lat_step.new_state(v_lat, v_long.abs(), cp.tyre.peak_tan_alpha);
            let long_step = slip_step(w.deflection.long, cp.tyre.relax_long, v_long, dt);
            let kappa = long_step.slip(w.omega * r - v_long);
            let (fx0, fy) = cp.tyre.forces(load, kappa, tan_alpha, grip);
            let roll_v = w.omega * r;
            let c_rr = cp.tyre.rolling_resistance * (1.0 + ROLLING_SPEED_COEFF * roll_v * roll_v);
            let roll = c_rr * k.rolling * load * r * (roll_v / 0.3).tanh();
            let fx_max = cp.tyre.fx_limit(load, fy, grip);
            // Implicit in the tyre's slip stiffness: solve for the new spin with the tyre force linearised about
            // now, with drive, rolling resistance and brake all included, so stiff tyres stay stable at 1 ms.
            let c_kappa = cp.tyre.long_stiffness(load, grip) * long_step.gain;
            let net = drive[i] - roll - fx0 * r;
            let mut new = brake_step(
                w.omega,
                a * net / (1.0 + a * c_kappa * r * r),
                a * brake / (1.0 + a * c_kappa * r * r),
            );
            let fx = (fx0 + c_kappa * (new - w.omega) * r).clamp(-fx_max, fx_max);
            if fx != fx0 + c_kappa * (new - w.omega) * r {
                // Past the friction limit: the force is fixed, so step the spin with it directly.
                new = brake_step(w.omega, a * (drive[i] - roll - fx * r), a * brake);
            }
            // Work on the wheel over the step at the mid-point spin; the brake took whatever is left, which is
            // exactly the brake's work for this integrator.
            let omega_mid = 0.5 * (w.omega + new);
            wheel_mid[i] = omega_mid;
            self.energy.brakes_j += (drive[i] - roll - fx * r) * omega_mid * dt
                - 0.5 * i_eff * (new * new - w.omega * w.omega);
            brake_work[i] = self.energy.brakes_j - brakes_before;
            self.energy.rolling_j += roll * omega_mid * dt;
            roll_work[i] = roll * omega_mid * dt;
            if (new * r).abs() < 0.05 * v_long.abs() {
                slide[i] = v_long.abs();
            }
            w.deflection.long =
                long_step.new_state(new * r - v_long, v_long.abs(), cp.tyre.peak_kappa);
            w.omega = new;
            w.fx = fx;
            w.fy = fy;
            w.slip_ratio = kappa;
            w.wheel_slip = (new * r - v_long) / v_long.abs().max(crate::tyre::LOW_SPEED);
            w.slip_angle = tan_alpha.atan();
            tyre_force[i] = (fx, fy);
        }

        // --- Clutch and engine speed, now that the wheels have moved.
        let wheel_avg_new = if driven.is_empty() {
            0.0
        } else {
            driven.iter().map(|&i| self.wheels[i].omega).sum::<f64>() / driven.len() as f64
        };
        let omega_in_new = ratio * wheel_avg_new;
        let pt = &mut self.powertrain;
        if connected && pt.clutch_locked {
            pt.engine_omega = omega_in_new;
        } else {
            let slip_before = pt.engine_omega - omega_in;
            let t_clutch = if connected { t_flow } else { 0.0 };
            pt.engine_omega = (pt.engine_omega + dt * (t_eng - t_clutch) / eng.inertia).max(0.0);
            let slip_mid = 0.5 * (slip_before + pt.engine_omega - omega_in_new);
            self.energy.clutch_j += t_clutch * slip_mid * dt;
            let slip_after = pt.engine_omega - omega_in_new;
            let crossed = slip_before.signum() != slip_after.signum() || slip_after.abs() < 0.5;
            if connected
                && engagement >= 0.999
                && crossed
                && t_eng.abs() <= capacity
                && omega_in_new.abs() > 0.5 * idle_omega
            {
                // Snap together; the tiny energy difference is clutch work.
                self.energy.clutch_j +=
                    0.5 * eng.inertia * (pt.engine_omega.powi(2) - omega_in_new.powi(2));
                pt.engine_omega = omega_in_new;
                pt.clutch_locked = true;
            }
        }
        let engine_mid = 0.5 * (engine_omega_before + self.powertrain.engine_omega);
        let crank = t_eng * engine_mid * dt;
        self.energy.crank_work_j += crank;
        let combustion = (t_eng - deploy + harvest) * engine_mid * dt;
        if combustion < 0.0 {
            self.energy.engine_braking_j += -combustion;
        }
        if let Some(h) = &eng.hybrid {
            let w = engine_mid.max(0.0);
            let out = deploy * w * dt;
            let back = harvest * w * dt;
            self.energy.electric_j += out;
            self.energy.harvest_j += back;
            let pt = &mut self.powertrain;
            pt.store_j = (pt.store_j - out / h.efficiency
                + back * h.efficiency
                + h.exhaust_w * throttle * dt)
                .clamp(0.0, h.store_j);
        }
        let fuel = eng.fuel_power_on_boost(omega_to_rpm(engine_mid), throttle, boost) * dt;
        self.energy.fuel_j += fuel;
        self.energy.fuel_kg += fuel / eng.fuel_energy_j_per_kg;
        if connected {
            let in_mid = 0.5 * (omega_in + omega_in_new);
            let into_gearbox = t_flow * in_mid;
            let out_of_axle: f64 = driven.iter().map(|&i| drive[i] * wheel_mid[i]).sum();
            self.energy.drivetrain_j += (into_gearbox - out_of_axle) * dt;
        }

        // --- Forces on the body.
        let body = &mut self.body;
        body.apply_force(DVec3::new(0.0, 0.0, -p.mass * env.gravity));
        self.energy.body_ground_j += body_ground(body, p, ground, clearance, dt);
        self.energy.water_j += water_body(body, p, &self.water, dt);
        for i in 0..4 {
            // Tyres ploughing through water: a river or lake (drag on the part of each one under it, against the
            // current), or rain standing on the road (a puddle tugs the car towards it).
            if let Some(k) = contacts[i].as_ref() {
                let (d, flow) = match self.water.cols[i] {
                    Some(w) if depth[i] > film[i] => {
                        (depth[i].min(2.0 * p.corners[i].tyre.radius), w.flow)
                    }
                    _ => (film[i], DVec3::ZERO),
                };
                if d > 0.0005 {
                    let v = body.point_velocity(k.point);
                    let rel = v - flow;
                    let rel = rel - DVec3::Z * rel.z;
                    let f = -0.5 * WATER_DENSITY * WATER_CD * TYRE_WIDTH * d * rel.length() * rel;
                    body.apply_force_at(f, k.point);
                    self.energy.water_j -= f.dot(v) * dt;
                }
            }
        }
        for i in 0..4 {
            if let Some(k) = contacts[i].as_ref() {
                body.apply_force_at(k.normal * self.wheels[i].load, k.mount);
                let (f, lat) = frames[i];
                let (fx, fy) = tyre_force[i];
                body.apply_force_at(f * fx + lat * fy, k.point);
            }
        }
        let v = body.vel;
        let drag = -0.5
            * env.air_density
            * p.aero.drag_area
            * self.condition.drag_scale()
            * (1.0 - self.slipstream.clamp(0.0, MAX_SLIPSTREAM))
            * v.length()
            * v;
        body.apply_force(drag);
        let q = 0.5 * env.air_density * vx * vx;
        let front = body.to_world(DVec3::new(p.cg_to_front, 0.0, 0.0));
        let rear = body.to_world(DVec3::new(-p.cg_to_rear, 0.0, 0.0));
        // Ground effect: each axle's lift area changes with that axle's ride height.
        let extra = |a: usize| {
            0.5 * (self.wheels[2 * a].compression + self.wheels[2 * a + 1].compression)
                - p.aero.static_compression[a]
        };
        let lift_f = up * q * p.aero.lift_area_front * p.aero.ground_effect(extra(0));
        let lift_r = up * q * p.aero.lift_area_rear * p.aero.ground_effect(extra(1));
        body.apply_force_at(lift_f, front);
        body.apply_force_at(lift_r, rear);

        body.integrate(dt);
        // Book body-coupled work at the mid-step velocity the semi-implicit Euler step actually moved through,
        // so centripetal and braking kinetic-energy changes close tightly in the ledger.
        let vel_mid = 0.5 * (vel_before + body.vel);
        let ang_vel_mid = 0.5 * (ang_vel_before + body.ang_vel);
        let point_vel_mid = |pt: DVec3| vel_mid + ang_vel_mid.cross(pt - pos_before);
        for i in 0..4 {
            if let Some(k) = contacts[i].as_ref() {
                let r = p.corners[i].tyre.radius;
                let (f, lat) = frames[i];
                let (fx, fy) = tyre_force[i];
                let vc_mid = point_vel_mid(k.point);
                let work = (fx * (wheel_mid[i] * r - vc_mid.dot(f)) - fy * vc_mid.dot(lat)) * dt;
                self.energy.tyre_slip_j += work;
                slip_work[i] = work;
                let rate_mid = -k.normal.dot(point_vel_mid(k.mount)) / k.n_up;
                self.energy.tyre_slip_j += geometry[i] * rate_mid * dt;
                self.energy.dampers_j += damper_force[i] * rate_mid * dt;
            }
        }
        self.energy.aero_drag_j += -drag.dot(vel_mid) * dt;
        self.energy.aero_lift_j -=
            (lift_f.dot(point_vel_mid(front)) + lift_r.dot(point_vel_mid(rear))) * dt;
        self.energy.distance_m += (body.vel - DVec3::Z * body.vel.z).length() * dt;
        self.accel = (body.vel - vel_before) / dt;
        let fuel_l = (self.energy.fuel_kg - fuel_before) / crate::energy::PETROL_DENSITY;
        self.condition
            .update(dt, slip_work, roll_work, body.vel.length(), slide, fuel_l);
        let discs = std::array::from_fn(|i| p.corners[i].disc);
        self.condition
            .update_brakes(dt, brake_work, discs, body.vel.length());
        self.time += dt;
    }

    pub fn telemetry(&self) -> Telemetry {
        let fwd = self.forward();
        let up = self.up();
        let left = up.cross(fwd);
        let g = 9.81;
        let wheels = std::array::from_fn(|i| {
            let w = &self.wheels[i];
            WheelTelemetry {
                load_n: w.load,
                slip_ratio: w.slip_ratio,
                slip_angle_deg: w.slip_angle.to_degrees(),
                long_force_n: w.fx,
                lat_force_n: w.fy,
                compression_m: w.compression,
                contact: w.contact,
                rpm: omega_to_rpm(w.omega),
                brake_temp_c: self.condition.brake_temp_c[i],
            }
        });
        Telemetry {
            time_s: self.time,
            position: self.body.pos.to_array(),
            orientation: self.body.rot.to_array(),
            speed_kmh: self.speed() * 3.6,
            forward_speed_ms: self.forward_speed(),
            long_accel_g: self.accel.dot(fwd) / g,
            lat_accel_g: self.accel.dot(left) / g,
            yaw_rate_deg_s: self.body.ang_vel.dot(up).to_degrees(),
            engine_rpm: self.powertrain.rpm(),
            gear: self.powertrain.gear,
            throttle: self.powertrain.effective_throttle,
            clutch_engagement: self.powertrain.engagement,
            steer_angle_deg: self.steer_angle.to_degrees(),
            wheels,
            energy: self.energy.clone(),
            litres_per_100km: self.energy.litres_per_100km(),
            kwh_per_100km: self.energy.kwh_per_100km(),
        }
    }
}

/// Most drag a slipstream can take away (estimated; wind-tunnel and road tests find up to about half for a car
/// tucked close behind a lorry).
pub const MAX_SLIPSTREAM: f64 = 0.6;

/// Advance a spin speed by `change` (from the other torques) with a friction brake that can remove up to
/// `brake` of spin speed. The brake opposes motion and can hold the wheel still, but never reverses it.
fn brake_step(omega: f64, change: f64, brake: f64) -> f64 {
    if brake <= 0.0 {
        return omega + change;
    }
    if omega.abs() < 1e-12 {
        // Stopped: the brake holds unless the other torques overcome it.
        return if change.abs() <= brake {
            0.0
        } else {
            change - brake * change.signum()
        };
    }
    let new = omega + change - brake * omega.signum();
    if new * omega < 0.0 {
        0.0
    } else {
        new
    }
}

/// Stiffness of the body against the ground, per touching point, as a multiple of the car's weight per metre:
/// four points carry the car with about 1 cm of give. Estimated, like the friction below.
const BODY_STIFFNESS: f64 = 25.0;
/// Friction of bodywork sliding on the ground (painted metal and plastic on asphalt or grass). Estimated.
const BODY_FRICTION: f64 = 0.5;

/// Density of fresh water, kg/m³ (published: 1000 at 4 °C, 998 at 20 °C).
const WATER_DENSITY: f64 = 1000.0;
/// Drag coefficient of a car's body or a tyre pushed through water (estimated: a bluff box, Cd about 1).
const WATER_CD: f64 = 1.05;
/// Share of the body's box that keeps water out and so floats it (estimated: an open cockpit and sidepods flood,
/// so only the tub and the bodywork's closed parts count. With it the F1 car never quite floats: fully under, the
/// water carries about three quarters of its weight, so it sits light on its tyres and a current can shove it.
/// A closed road car holds far more air and floats in about half a metre, as road safety advice says).
const HULL_SHARE: f64 = 0.06;
/// How far the body's floor sits below the centre of gravity, as a share of the centre's height (estimated).
const FLOOR_SHARE: f64 = 0.8;
/// How high the engine's air intake is, as a share of the roof's height above the centre of gravity
/// (estimated: an airbox just under the top of the car).
const INTAKE_SHARE: f64 = 0.8;
/// Tread width that ploughs through water, m (estimated: a wide racing tyre).
const TYRE_WIDTH: f64 = 0.32;
/// How far the car moves before the water round it is looked up again, m (estimated: well under a wheel).
const WATER_LOOKUP: f64 = 0.3;

/// The water under the car's four quarters (FL, FR, RL, RR, the same order as the wheels), as last looked up.
#[derive(Clone, Debug, Default)]
struct WaterCache {
    at: Option<DVec3>,
    cols: [Option<crate::ground::WaterHit>; 4],
}

impl WaterCache {
    /// Look the water up again once the car has moved [`WATER_LOOKUP`] from where it was last looked up.
    fn refresh(&mut self, body: &RigidBody, p: &VehicleParams, ground: &dyn Ground) {
        let here = body.pos - DVec3::Z * body.pos.z;
        if self.at.is_some_and(|a| a.distance(here) < WATER_LOOKUP) {
            return;
        }
        self.at = Some(here);
        for (i, c) in quarters(p).iter().enumerate() {
            let at = body.to_world(*c);
            self.cols[i] = ground.water(at.x, at.y);
        }
    }
}

/// The middles of the body's four quarters at its floor, in body coordinates (FL, FR, RL, RR).
fn quarters(p: &VehicleParams) -> [DVec3; 4] {
    let (l, w, z) = (
        p.footprint.half_length * 0.5,
        p.footprint.half_width * 0.5,
        -p.cg_height * FLOOR_SHARE,
    );
    [
        DVec3::new(l, w, z),
        DVec3::new(l, -w, z),
        DVec3::new(-l, w, z),
        DVec3::new(-l, -w, z),
    ]
}

/// Grip a tyre keeps with `depth` m of water over the road (estimated: a film is the rain's business, see
/// [`Environment::aquaplane_loss`]; deeper, the tread loses touch and the tyre floats on a wedge of water, down to
/// a third of its grip once the water is up to the axle).
fn ford_grip(depth: f64, radius: f64) -> f64 {
    let x = ((depth - 0.02) / radius).clamp(0.0, 1.0);
    1.0 - 0.67 * x
}

/// Water on the body: buoyancy from the part of its box under the surface, and drag from moving through the
/// water (relative to the current, so a river pushes a car downstream). Each quarter of the body is a column of
/// its own, so a car half in the water tips. Returns the work the water took from the car (negative when the
/// current or buoyancy did work on it).
fn water_body(body: &mut RigidBody, p: &VehicleParams, water: &WaterCache, dt: f64) -> f64 {
    let (l, w) = (p.footprint.half_length, p.footprint.half_width);
    let tall = p.cg_height * FLOOR_SHARE + p.roof_above_cg;
    let area = l * w;
    let fwd = body.rot * DVec3::X;
    let side = body.rot * DVec3::Y;
    let mut work = 0.0;
    for (i, c) in quarters(p).iter().enumerate() {
        let Some(hit) = water.cols[i] else {
            continue;
        };
        let floor = body.to_world(*c);
        let sub = (hit.level - floor.z).clamp(0.0, tall);
        if sub <= 0.0 {
            continue;
        }
        let at = body.to_world(*c + DVec3::Z * (sub * 0.5));
        let v = body.point_velocity(at);
        let rel = v - hit.flow;
        let (vx, vy, vz) = (rel.dot(fwd), rel.dot(side), rel.z);
        let q = 0.5 * WATER_DENSITY * WATER_CD;
        // Drag can stop this quarter's motion through the water within a step but never reverse it: explicit
        // quadratic drag that overshoots grows each step (a car knocked hard in deep water used to be thrown out
        // at hundreds of m/s).
        let most = 0.25 * p.mass / dt;
        let stop = |k: f64, v: f64| (q * k * v.abs() * v).clamp(-most * v.abs(), most * v.abs());
        let drag =
            -(fwd * stop(sub * w, vx) + side * stop(sub * l, vy) + DVec3::Z * stop(area, vz));
        let lift = DVec3::Z * (WATER_DENSITY * 9.81 * area * sub * HULL_SHARE);
        let f = drag + lift;
        body.apply_force_at(f, at);
        work -= f.dot(v) * dt;
    }
    work
}

/// Wheel clearance summary collected during suspension sampling for [`body_ground`]'s broad-phase guard.
#[derive(Clone, Copy, Debug)]
struct BodyGroundClearance {
    max_wheel_ground_z: f64,
    all_wheels_contact: bool,
    all_wheels_paved: bool,
}

/// The body box touching the ground: when the car has rolled over or lands nose first, its corners (at the
/// height of the centre of gravity and at the roof) are pushed out of the ground and slide with friction,
/// instead of the car falling through it. In normal driving nothing below the wheels' reach touches. Returns
/// the work the ground took out of the car this step, J.
fn body_ground(
    body: &mut RigidBody,
    p: &VehicleParams,
    ground: &dyn Ground,
    clearance: BodyGroundClearance,
    dt: f64,
) -> f64 {
    let (l, w, roof) = (
        p.footprint.half_length,
        p.footprint.half_width,
        p.roof_above_cg,
    );
    let ex = body.rot * DVec3::X;
    let ey = body.rot * DVec3::Y;
    let ez = body.rot * DVec3::Z;
    let min_bot_z = body.pos.z - l * ex.z.abs() - w * ey.z.abs();
    let min_corner_z = min_bot_z + (roof * ez.z).min(0.0);

    // Broad-phase 1: on a flat ground plane, no corner can penetrate if the lowest corner sits above the plane.
    if let Some(flat_h) = ground.flat_height() {
        if min_corner_z >= flat_h + 1e-9 {
            return 0.0;
        }
    }

    // Broad-phase 2: upright on bounded-grade paved road with all 4 wheels in contact, each corner's ground
    // height is bounded by the highest wheel ground height plus overhang * max_grade.
    if clearance.all_wheels_contact && clearance.all_wheels_paved && ez.z > 0.9 {
        if let Some(max_grade) = ground.max_on_road_grade() {
            let mut max_overhang_bot = 0.0f64;
            let mut max_overhang_top = 0.0f64;
            for (cx, cy, idx) in [(l, w, 0usize), (l, -w, 1), (-l, w, 2), (-l, -w, 3)] {
                let m = p.corners[idx].mount;
                let dxy2 = (cx - m.x).powi(2) + (cy - m.y).powi(2);
                max_overhang_bot = max_overhang_bot.max((dxy2 + m.z * m.z).sqrt());
                max_overhang_top = max_overhang_top.max((dxy2 + (roof - m.z).powi(2)).sqrt());
            }
            const EXTRA_MARGIN: f64 = 0.05;
            let clear_bot = min_bot_z
                > clearance.max_wheel_ground_z + max_overhang_bot * max_grade + EXTRA_MARGIN;
            let clear_top = min_bot_z + roof * ez.z
                > clearance.max_wheel_ground_z + max_overhang_top * max_grade + EXTRA_MARGIN;
            if clear_bot && clear_top {
                return 0.0;
            }
        }
    }

    let k = BODY_STIFFNESS * p.mass * 9.81 / 0.04;
    let c = 0.5 * (k * p.mass * 0.25).sqrt();
    let mut work = 0.0;
    for x in [-l, l] {
        for y in [-w, w] {
            for z in [0.0, roof] {
                let at = body.to_world(DVec3::new(x, y, z));
                let h = ground.height_at(at.x, at.y, at.z);
                if at.z >= h {
                    continue;
                }
                let (h, n) = ground.height_normal_at(at.x, at.y, at.z);
                let depth = (h - at.z) * n.z;
                if depth <= 0.0 {
                    continue;
                }
                let v = body.point_velocity(at);
                let vn = v.dot(n);
                let push = (k * depth - c * vn).max(0.0);
                let slide = v - n * vn;
                let rub = -slide / slide.length().max(0.05) * BODY_FRICTION * push;
                let f = n * push + rub;
                body.apply_force_at(f, at);
                work -= f.dot(v) * dt;
            }
        }
    }
    work
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ground::FlatGround;
    use crate::world::World;

    const MX5: &str = include_str!("../../../vehicles/mx5-nd2.json");
    const F1: &str = include_str!("../../../vehicles/f1-2025.json");

    /// Flat ground with water `depth` m deep (and running at `flow`) past x = `from`.
    struct Pond {
        from: f64,
        depth: f64,
        flow: DVec3,
    }

    impl Ground for Pond {
        fn sample(&self, x: f64, y: f64) -> crate::ground::GroundHit {
            FlatGround::default().sample(x, y)
        }
        fn water(&self, x: f64, _y: f64) -> Option<crate::ground::WaterHit> {
            (x > self.from).then_some(crate::ground::WaterHit {
                level: self.depth,
                flow: self.flow,
            })
        }
    }

    /// The F1 car rolling at `speed` m/s along +x towards a pond, coasting in neutral for `steps` ms.
    fn into_pond(pond: Pond, speed: f64, steps: usize, throttle: f64) -> (World, crate::VehicleId) {
        let spec = apex_spec::parse_vehicle(F1).unwrap();
        let mut world = World::new(Box::new(pond), Environment::default());
        let id = world
            .add_spec(&spec, Mode::Realistic, 0.0, 0.0, 0.0)
            .unwrap();
        for _ in 0..500 {
            world.substep_once();
        }
        let env = world.env;
        {
            let v = world.vehicle_mut(id);
            v.body.vel = v.forward() * speed;
            for (w, c) in v.wheels.iter_mut().zip(&v.params.corners) {
                w.omega = speed / c.tyre.radius;
            }
            v.reset_energy(&env);
        }
        for _ in 0..steps {
            world.set_controls(
                id,
                Controls {
                    throttle,
                    ..Default::default()
                },
            );
            world.substep_once();
        }
        (world, id)
    }

    #[test]
    fn wading_through_water_slows_the_car_and_the_books_still_close() {
        let still = DVec3::ZERO;
        let dry = into_pond(
            Pond {
                from: 1e9,
                depth: 0.0,
                flow: still,
            },
            20.0,
            1500,
            0.0,
        );
        let wet = into_pond(
            Pond {
                from: 0.0,
                depth: 0.25,
                flow: still,
            },
            20.0,
            1500,
            0.0,
        );
        let (dv, wv) = (dry.0.vehicle(dry.1), wet.0.vehicle(wet.1));
        assert!(wv.water_depth > 0.2, "depth {}", wv.water_depth);
        assert!(!wv.drowned);
        // A quarter of a metre of water takes speed off far faster than rolling on dry tarmac.
        assert!(
            wv.speed() < dv.speed() - 4.0,
            "wet {} dry {}",
            wv.speed(),
            dv.speed()
        );
        assert!(
            wv.energy.water_j > 1000.0,
            "water took {} J",
            wv.energy.water_j
        );
        let env = wet.0.env;
        let err = wv.energy_balance_error(&env).abs();
        assert!(
            err < 0.01 * wv.energy.losses_j().abs().max(1000.0),
            "balance off by {err} J"
        );
    }

    /// Flat ground in a downpour with puddles down its left side (y > 0) and a drained crown on the right.
    struct PuddleSide;

    impl Ground for PuddleSide {
        fn sample(&self, x: f64, y: f64) -> crate::ground::GroundHit {
            FlatGround::default().sample(x, y)
        }
        fn pool(&self, _x: f64, y: f64) -> f64 {
            if y > 0.0 {
                1.6
            } else {
                0.4
            }
        }
    }

    #[test]
    fn a_puddle_under_one_side_tugs_the_car_towards_it_and_floats_those_tyres_first() {
        let spec = apex_spec::parse_vehicle(F1).unwrap();
        let env = Environment {
            wetness: 1.0,
            ..Environment::default()
        };
        let mut world = World::new(Box::new(PuddleSide), env);
        let id = world
            .add_spec(&spec, Mode::Realistic, 0.0, 0.0, 0.0)
            .unwrap();
        for _ in 0..500 {
            world.substep_once();
        }
        let speed = 45.0;
        {
            let v = world.vehicle_mut(id);
            v.body.vel = v.forward() * speed;
            for (w, c) in v.wheels.iter_mut().zip(&v.params.corners) {
                w.omega = speed / c.tyre.radius;
            }
            v.reset_energy(&env);
        }
        for _ in 0..800 {
            world.set_controls(id, Controls::default());
            world.substep_once();
        }
        let v = world.vehicle(id);
        // The left tyres drag through deeper water: the nose swings left (yaw up, towards +y).
        let heading = v.forward();
        assert!(heading.y > 0.002, "heading {heading:?}");
        assert!(
            env.aquaplane_loss_at(speed, 0.0, 1.6) > env.aquaplane_loss_at(speed, 0.0, 0.4) + 0.2,
            "the puddle side floats first"
        );
        assert!(v.energy.water_j > 100.0, "film took {} J", v.energy.water_j);
        let err = v.energy_balance_error(&env).abs();
        assert!(
            err < 0.01 * v.energy.losses_j().abs().max(1000.0),
            "balance off by {err} J"
        );
    }

    #[test]
    fn deep_water_drowns_the_engine_and_a_current_carries_the_car_off() {
        let flow = DVec3::new(0.0, 2.0, 0.0);
        let (world, id) = into_pond(
            Pond {
                from: -100.0,
                depth: 1.6,
                flow,
            },
            0.0,
            4000,
            1.0,
        );
        let v = world.vehicle(id);
        assert!(v.drowned, "intake should be under");
        // Floated off its wheels and pushed downstream by the river.
        assert!(v.body.pos.y > 1.0, "drifted {} m", v.body.pos.y);
        assert!(v.body.vel.y > 0.3, "drifting at {} m/s", v.body.vel.y);
    }

    #[test]
    fn rollover_and_vertical_orientation_produce_no_nans() {
        let spec = apex_spec::parse_vehicle(MX5).unwrap();
        for rot in [
            // Nose straight up (+90° pitch): body heading is parallel to ground normal (0, 0, 1).
            DQuat::from_rotation_y(-std::f64::consts::FRAC_PI_2),
            // Rolled 90° onto its side: body_left aligns with ground normal.
            DQuat::from_rotation_x(std::f64::consts::FRAC_PI_2),
            // Completely upside down (180° roll).
            DQuat::from_rotation_x(std::f64::consts::PI),
        ] {
            let mut world = World::new(Box::new(FlatGround::default()), Environment::default());
            let id = world
                .add_spec(&spec, Mode::Realistic, 0.0, 0.0, 0.0)
                .unwrap();
            {
                let v = world.vehicle_mut(id);
                v.body.pos.z = 0.6;
                v.body.rot = rot;
                v.body.vel = DVec3::new(15.0, 3.0, -1.0);
                v.body.ang_vel = DVec3::new(1.5, 0.5, 0.2);
            }
            for _ in 0..500 {
                world.set_controls(
                    id,
                    Controls {
                        throttle: 0.5,
                        brake: 0.2,
                        steer: 0.3,
                        ..Default::default()
                    },
                );
                world.substep_once();
            }
            let v = world.vehicle(id);
            assert!(v.body.pos.is_finite(), "non-finite pos: {:?}", v.body.pos);
            assert!(v.body.vel.is_finite(), "non-finite vel: {:?}", v.body.vel);
            assert!(
                v.body.ang_vel.is_finite(),
                "non-finite ang_vel: {:?}",
                v.body.ang_vel
            );
            assert!(v.body.rot.is_finite(), "non-finite rot: {:?}", v.body.rot);
            for (i, w) in v.wheels.iter().enumerate() {
                assert!(
                    w.omega.is_finite()
                        && w.fx.is_finite()
                        && w.fy.is_finite()
                        && w.slip_ratio.is_finite()
                        && w.slip_angle.is_finite(),
                    "wheel {i} has NaN/Inf: {w:?}"
                );
            }
        }
    }

    #[test]
    fn reverse_gear_braking_engages_abs() {
        let spec = apex_spec::parse_vehicle(MX5).unwrap();
        let run = |mode: Mode| {
            let mut world = World::new(Box::new(FlatGround::default()), Environment::default());
            let id = world.add_spec(&spec, mode, 0.0, 0.0, 0.0).unwrap();
            for _ in 0..500 {
                world.substep_once();
            }
            let env = world.env;
            {
                let v = world.vehicle_mut(id);
                let fwd = v.forward();
                v.body.vel = -fwd * 20.0;
                for (w, c) in v.wheels.iter_mut().zip(&v.params.corners) {
                    w.omega = -20.0 / c.tyre.radius;
                }
                v.powertrain.gear = -1;
                v.powertrain.target_gear = -1;
                v.powertrain.clutch_locked = false;
                v.reset_energy(&env);
            }
            let mut min_abs = 1.0f64;
            let mut locked_steps = 0usize;
            for _ in 0..1000 {
                world.set_controls(
                    id,
                    Controls {
                        brake: 1.0,
                        clutch: Some(1.0),
                        ..Default::default()
                    },
                );
                world.substep_once();
                let v = world.vehicle(id);
                for w in &v.wheels {
                    min_abs = min_abs.min(w.abs_scale);
                }
                if v.forward_speed() < -3.0 && v.wheels[0].omega.abs() < 1.0 {
                    locked_steps += 1;
                }
            }
            (min_abs, locked_steps)
        };
        let (real_abs, real_locked) = run(Mode::Realistic);
        let (fun_abs, fun_locked) = run(Mode::Fun);
        assert_eq!(real_abs, 1.0, "Realistic mode has no ABS");
        assert!(
            real_locked > 100,
            "full brake in reverse should lock without ABS"
        );
        assert!(
            fun_abs < 0.85,
            "ABS must modulate when braking in reverse (min abs_scale {fun_abs})"
        );
        assert_eq!(
            fun_locked, 0,
            "ABS must prevent front wheel lockup while braking in reverse"
        );
    }

    struct CountingGround<G> {
        inner: G,
        sample_at_calls: std::sync::Arc<std::sync::atomic::AtomicUsize>,
        height_at_calls: std::sync::Arc<std::sync::atomic::AtomicUsize>,
        height_normal_at_calls: std::sync::Arc<std::sync::atomic::AtomicUsize>,
    }

    impl<G: Ground> CountingGround<G> {
        fn new(
            inner: G,
        ) -> (
            Self,
            std::sync::Arc<std::sync::atomic::AtomicUsize>,
            std::sync::Arc<std::sync::atomic::AtomicUsize>,
            std::sync::Arc<std::sync::atomic::AtomicUsize>,
        ) {
            let sample_at_calls = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
            let height_at_calls = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
            let height_normal_at_calls =
                std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
            (
                Self {
                    inner,
                    sample_at_calls: sample_at_calls.clone(),
                    height_at_calls: height_at_calls.clone(),
                    height_normal_at_calls: height_normal_at_calls.clone(),
                },
                sample_at_calls,
                height_at_calls,
                height_normal_at_calls,
            )
        }
    }

    impl<G: Ground> Ground for CountingGround<G> {
        fn sample(&self, x: f64, y: f64) -> crate::ground::GroundHit {
            self.inner.sample(x, y)
        }

        fn sample_at(&self, x: f64, y: f64, z: f64) -> crate::ground::GroundHit {
            self.sample_at_calls
                .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            self.inner.sample_at(x, y, z)
        }

        fn height_at(&self, x: f64, y: f64, z: f64) -> f64 {
            self.height_at_calls
                .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            self.inner.height_at(x, y, z)
        }

        fn height_normal_at(&self, x: f64, y: f64, z: f64) -> (f64, DVec3) {
            self.height_normal_at_calls
                .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            self.inner.height_normal_at(x, y, z)
        }

        fn flat_height(&self) -> Option<f64> {
            self.inner.flat_height()
        }

        fn max_on_road_grade(&self) -> Option<f64> {
            self.inner.max_on_road_grade()
        }

        fn water(&self, x: f64, y: f64) -> Option<crate::ground::WaterHit> {
            self.inner.water(x, y)
        }

        fn pool(&self, x: f64, y: f64) -> f64 {
            self.inner.pool(x, y)
        }

        fn wall(&self, x: f64, y: f64, z: f64) -> Option<(f64, DVec3)> {
            self.inner.wall(x, y, z)
        }
    }

    /// Reference unguarded body-ground contact using `Ground::sample_at` on all 8 corners.
    fn body_ground_reference(
        body: &mut RigidBody,
        p: &VehicleParams,
        ground: &dyn Ground,
        dt: f64,
    ) -> f64 {
        let (l, w, roof) = (
            p.footprint.half_length,
            p.footprint.half_width,
            p.roof_above_cg,
        );
        let k = BODY_STIFFNESS * p.mass * 9.81 / 0.04;
        let c = 0.5 * (k * p.mass * 0.25).sqrt();
        let mut work = 0.0;
        for x in [-l, l] {
            for y in [-w, w] {
                for z in [0.0, roof] {
                    let at = body.to_world(DVec3::new(x, y, z));
                    let hit = ground.sample_at(at.x, at.y, at.z);
                    let n = hit.normal;
                    let depth = (hit.height - at.z) * n.z;
                    if depth <= 0.0 {
                        continue;
                    }
                    let v = body.point_velocity(at);
                    let vn = v.dot(n);
                    let push = (k * depth - c * vn).max(0.0);
                    let slide = v - n * vn;
                    let rub = -slide / slide.length().max(0.05) * BODY_FRICTION * push;
                    let f = n * push + rub;
                    body.apply_force_at(f, at);
                    work -= f.dot(v) * dt;
                }
            }
        }
        work
    }

    #[test]
    fn body_ground_makes_zero_queries_on_flat_and_paved_upright_driving() {
        use std::sync::atomic::Ordering;

        let spec = apex_spec::parse_vehicle(MX5).unwrap();

        // 1. FlatGround
        {
            let (ground, sample_at, height_at, height_normal_at) =
                CountingGround::new(FlatGround::default());
            let mut world = World::new(Box::new(ground), Environment::default());
            let id = world
                .add_spec(&spec, Mode::Realistic, 0.0, 0.0, 0.0)
                .unwrap();
            for _ in 0..200 {
                world.substep_once();
            }
            sample_at.store(0, Ordering::Relaxed);
            height_at.store(0, Ordering::Relaxed);
            height_normal_at.store(0, Ordering::Relaxed);
            for _ in 0..100 {
                world.set_controls(
                    id,
                    Controls {
                        throttle: 0.5,
                        ..Default::default()
                    },
                );
                world.substep_once();
            }
            assert_eq!(sample_at.load(Ordering::Relaxed), 400);
            assert_eq!(height_at.load(Ordering::Relaxed), 0);
            assert_eq!(height_normal_at.load(Ordering::Relaxed), 0);
        }

        // 2. Hilly TrackGround on paved asphalt
        {
            const HILL_LOOP: &str = include_str!("../../../tracks/hill-loop.json");
            let track = apex_spec::parse_track(HILL_LOOP).unwrap();
            let (ground, sample_at, height_at, height_normal_at) =
                CountingGround::new(crate::ground::TrackGround::new(&track));
            let mut world = World::new(Box::new(ground), Environment::default());
            let id = world
                .add_spec(&spec, Mode::Realistic, 0.0, 0.0, 0.0)
                .unwrap();
            for _ in 0..200 {
                world.substep_once();
            }
            sample_at.store(0, Ordering::Relaxed);
            height_at.store(0, Ordering::Relaxed);
            height_normal_at.store(0, Ordering::Relaxed);
            for _ in 0..100 {
                world.set_controls(
                    id,
                    Controls {
                        throttle: 0.4,
                        ..Default::default()
                    },
                );
                world.substep_once();
            }
            assert_eq!(sample_at.load(Ordering::Relaxed), 400);
            assert_eq!(height_at.load(Ordering::Relaxed), 0);
            assert_eq!(height_normal_at.load(Ordering::Relaxed), 0);
        }

        // 3. EndlessGround on paved asphalt
        {
            let mut road = apex_spec::Endless::new(42);
            road.ensure(500.0);
            let p0 = road.at(50.0).unwrap();
            let yaw = p0.dir[1].atan2(p0.dir[0]);
            let road = std::sync::Arc::new(std::sync::RwLock::new(road));
            let (ground, sample_at, height_at, height_normal_at) =
                CountingGround::new(crate::ground::EndlessGround::new(road));
            let mut world = World::new(Box::new(ground), Environment::default());
            let id = world
                .add_spec(&spec, Mode::Realistic, p0.pos[0], p0.pos[1], yaw)
                .unwrap();
            for _ in 0..200 {
                world.substep_once();
            }
            sample_at.store(0, Ordering::Relaxed);
            height_at.store(0, Ordering::Relaxed);
            height_normal_at.store(0, Ordering::Relaxed);
            for _ in 0..100 {
                world.set_controls(
                    id,
                    Controls {
                        throttle: 0.3,
                        ..Default::default()
                    },
                );
                world.substep_once();
            }
            assert_eq!(sample_at.load(Ordering::Relaxed), 400);
            assert_eq!(height_at.load(Ordering::Relaxed), 0);
            assert_eq!(height_normal_at.load(Ordering::Relaxed), 0);
        }
    }

    #[test]
    fn body_ground_matches_reference_across_ramps_crests_banks_compressions_and_rollovers() {
        use std::sync::atomic::Ordering;

        let spec = apex_spec::parse_vehicle(MX5).unwrap();
        let params = VehicleParams::from_spec(&spec).unwrap();
        let dt = 0.001;

        let check_case = |label: &str,
                          ground: &dyn Ground,
                          pos: DVec3,
                          rot: DQuat,
                          vel: DVec3,
                          ang_vel: DVec3,
                          expect_contact: bool| {
            let mut body_guarded = RigidBody::new(params.mass, params.inertia);
            body_guarded.pos = pos;
            body_guarded.rot = rot;
            body_guarded.vel = vel;
            body_guarded.ang_vel = ang_vel;
            let mut body_ref = body_guarded.clone();

            let up = rot * DVec3::Z;
            let mut max_wheel_ground_z = f64::NEG_INFINITY;
            let mut all_wheels_contact = true;
            let mut all_wheels_paved = true;
            for cp in &params.corners {
                let mount = body_guarded.to_world(cp.mount);
                let hit = ground.sample_at(mount.x, mount.y, mount.z);
                max_wheel_ground_z = max_wheel_ground_z.max(hit.height);
                all_wheels_paved &=
                    hit.surface == Surface::ASPHALT || hit.surface == Surface::WET_ASPHALT;
                let n_up = hit.normal.dot(up);
                let length = if n_up > 0.2 {
                    (hit.normal
                        .dot(mount - DVec3::new(mount.x, mount.y, hit.height))
                        - cp.tyre.radius)
                        / n_up
                } else {
                    f64::INFINITY
                };
                if length >= cp.suspension.travel {
                    all_wheels_contact = false;
                }
            }
            let clearance = BodyGroundClearance {
                max_wheel_ground_z,
                all_wheels_contact,
                all_wheels_paved,
            };

            let work_guarded = body_ground(&mut body_guarded, &params, ground, clearance, dt);
            let work_ref = body_ground_reference(&mut body_ref, &params, ground, dt);

            assert!(
                (work_guarded - work_ref).abs() <= 1e-12 * work_ref.abs().max(1.0),
                "{label}: work mismatch guarded={work_guarded} ref={work_ref}"
            );
            if expect_contact {
                assert!(
                    work_ref.abs() > 0.0,
                    "{label}: expected body-ground contact work"
                );
            }

            body_guarded.integrate(dt);
            body_ref.integrate(dt);
            assert!(
                (body_guarded.vel - body_ref.vel).length() <= 1e-12,
                "{label}: vel mismatch guarded={:?} ref={:?}",
                body_guarded.vel,
                body_ref.vel
            );
            assert!(
                (body_guarded.ang_vel - body_ref.ang_vel).length() <= 1e-12,
                "{label}: ang_vel mismatch guarded={:?} ref={:?}",
                body_guarded.ang_vel,
                body_ref.ang_vel
            );
        };

        // 1. Steep 40% ramp with non-penetrating clearance (verifies height_at only, 0 normal calls)
        let (steep_ramp, _, ramp_h, ramp_hn) = CountingGround::new(crate::ground::HeightFnGround {
            height: |x, _y| 0.40 * x,
            surface: |_, _| Surface::ASPHALT,
        });
        check_case(
            "steep_ramp_clear",
            &steep_ramp,
            DVec3::new(0.0, 0.0, 1.2),
            DQuat::from_rotation_y(-0.40_f64.atan()),
            DVec3::new(15.0, 0.0, 0.0),
            DVec3::ZERO,
            false,
        );
        assert_eq!(ramp_h.load(Ordering::Relaxed), 8);
        assert_eq!(ramp_hn.load(Ordering::Relaxed), 0);

        // 2. Steep ramp with nose digging in
        check_case(
            "steep_ramp_contact",
            &steep_ramp,
            DVec3::new(0.0, 0.0, 0.35),
            DQuat::IDENTITY,
            DVec3::new(10.0, 0.0, -1.5),
            DVec3::ZERO,
            true,
        );

        // 3. Sharp crest scraping corners
        let crest = crate::ground::HeightFnGround {
            height: |x, _y| 0.55 - 0.10 * x * x,
            surface: |_, _| Surface::ASPHALT,
        };
        check_case(
            "sharp_crest",
            &crest,
            DVec3::new(0.0, 0.0, 0.45),
            DQuat::from_rotation_y(0.25),
            DVec3::new(20.0, 0.0, -0.5),
            DVec3::new(0.0, 0.4, 0.0),
            true,
        );

        // 4. Heavy bottoming-out compression on flat ground
        let flat = FlatGround::default();
        check_case(
            "bottoming_out_flat",
            &flat,
            DVec3::new(0.0, 0.0, 0.08),
            DQuat::from_rotation_y(0.12),
            DVec3::new(12.0, 0.0, -2.0),
            DVec3::new(0.0, 0.3, 0.0),
            true,
        );

        // 5. Steep off-road bank (grass surface bypasses paved-road guard)
        let bank = crate::ground::HeightFnGround {
            height: |_x: f64, y: f64| 0.55 * y.max(0.0),
            surface: |_, _| Surface::GRASS,
        };
        check_case(
            "off_road_bank",
            &bank,
            DVec3::new(0.0, 0.4, 0.42),
            DQuat::from_rotation_x(0.1),
            DVec3::new(8.0, 3.0, -0.5),
            DVec3::new(0.2, 0.0, 0.0),
            true,
        );

        // 6. Rollover (90 deg on side and 180 deg upside down)
        check_case(
            "rollover_90",
            &flat,
            DVec3::new(0.0, 0.0, 0.5),
            DQuat::from_rotation_x(std::f64::consts::FRAC_PI_2),
            DVec3::new(10.0, 2.0, -1.0),
            DVec3::new(1.0, 0.0, 0.2),
            true,
        );
        check_case(
            "rollover_180",
            &flat,
            DVec3::new(0.0, 0.0, 0.5),
            DQuat::from_rotation_x(std::f64::consts::PI),
            DVec3::new(12.0, -1.0, -1.5),
            DVec3::new(0.5, 0.3, 0.1),
            true,
        );
    }
}
