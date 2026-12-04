//! Baked engine sound. A physical model of the engine's breathing is run once, offline, over a grid of engine
//! speeds and loads, and each grid point is saved as a short seamless loop. While driving, the audio thread only
//! crossfades between the nearest loops, so the expensive model costs nothing at run time.
//!
//! The model, per cylinder:
//! - The cylinder: a slider-crank volume and the gas in it. When the exhaust valve opens the gas blows down
//!   through the valve (compressible orifice flow, choked when the pressure ratio is high enough), and the piston
//!   then pushes the rest out. The flow depends on the pressure in the runner, so waves coming back up the pipe
//!   change how the next cylinder empties, as they do in a real header.
//! - The exhaust: each cylinder's runner is a pair of digital waveguides (sound travelling each way at the speed
//!   of sound in hot exhaust gas). The runners meet in a collector junction that scatters the waves by pipe area,
//!   then one pipe to the tail, where low frequencies reflect back up and high frequencies leave. A twin system
//!   (`dual_separate`) has a collector and tail per bank.
//! - The intake: the piston draws air in during the intake stroke through a runner and an air box; that noise
//!   passes the throttle, so it grows with load.
//! - Nothing in a real engine repeats exactly: combustion pressure varies cycle to cycle (more at idle and light
//!   throttle), the gas flow carries turbulent noise, the valves clatter as they seat, and the sound reaches you
//!   with reflections off the road and the car's body. Every pipe loses a little at each reflection, more at high
//!   frequencies, so no pipe mode rings on as a whine.
//! - What you hear is the radiated sound, proportional to the rate of change of the volume flow out of each
//!   opening (a pulsating sphere), with the muffler's losses on the tail.
//!
//! Most constants are typical values for a modern petrol engine, so they are estimates; they are named below.

use crate::sound::SoundProfile;
use apex_spec::HeaderKind;
use std::f64::consts::{PI, TAU};

/// The baked loops' sample rate. The audio thread plays them at any output rate, because it reads them by
/// position in the engine cycle rather than by sample.
pub const RATE: f64 = 48_000.0;
/// Engine cycles in every loop. All loops hold the same number of cycles, so they stay in step when crossfaded.
pub const CYCLES: u32 = 8;
/// Throttle positions baked: closed (overrun), half, full.
pub const LOADS: [f64; 3] = [0.0, 0.5, 1.0];
/// Engine speeds baked, from just under idle to just past the redline, closer together towards the redline.
pub const RPM_POINTS: usize = 14;
/// Cycles run before a loop is recorded, so the waves in the pipes have settled.
const WARM_CYCLES: u32 = 3;
/// Crossfade that joins the loop's end to its start, seconds.
const SEAM_S: f64 = 0.004;
/// How much of each loop's level difference to remove: 0.4 turns a 40 dB range into 24 dB.
pub const LEVEL_COMPRESSION: f64 = 0.4;
/// Est. turbulence: broadband noise riding on the gas flow through the valves, out of the tail pipe and into
/// the intake, as a fraction of that flow.
const VALVE_TURBULENCE: f64 = 0.04;
const JET_TURBULENCE: f64 = 0.1;
const INTAKE_TURBULENCE: f64 = 0.06;
/// Est. valvetrain clatter (valves seating, about 2.6 kHz and 6.5 kHz panel and head ringing), as a level below
/// the exhaust at the redline, dB.
const VALVETRAIN_DB: f64 = -26.0;
/// Est. where you hear it from: the road reflects the sound 1.3 ms later at 0.55, the car's body 4.7 ms later at 0.25.
const REFLECTIONS: [(f64, f64); 2] = [(0.0013, 0.55), (0.0047, 0.25)];
/// Integration steps per sample for the cylinder gas.
const SUBSTEPS: usize = 2;

const P_ATM: f64 = 101_325.0;
/// Gas constant and ratio of specific heats for exhaust gas.
const R_GAS: f64 = 287.0;
const GAMMA: f64 = 1.33;
/// Exhaust gas temperature in the pipes (~750 K), and the speed of sound at it, m/s.
const T_PIPE: f64 = 750.0;
const C_EXHAUST: f64 = 549.0;
const C_AIR: f64 = 343.0;
/// Est. geometry: compression ratio, connecting rod over crank radius, square bore and stroke.
const COMPRESSION: f64 = 10.5;
const ROD_RATIO: f64 = 3.3;
/// Est. valve timing, degrees after firing top dead centre: exhaust opens at 130° and stays open 250°; intake opens
/// at 350° and stays open 240°.
const EVO_DEG: f64 = 130.0;
const EXHAUST_OPEN_DEG: f64 = 250.0;
const IVO_DEG: f64 = 350.0;
const INTAKE_OPEN_DEG: f64 = 240.0;
/// Est. two exhaust valves per cylinder, each 0.32 bore across, lifting a quarter of their diameter, flow
/// coefficient 0.65.
const EXHAUST_VALVES: f64 = 2.0;
const VALVE_DIA_PER_BORE: f64 = 0.32;
const VALVE_CD: f64 = 0.65;
/// Est. primary runner diameter (per bore) and length; an unequal-length header's long runners are this much longer.
const RUNNER_DIA_PER_BORE: f64 = 0.38;
const RUNNER_M: f64 = 0.5;
const UNEQUAL_EXTRA_M: f64 = 0.5;
/// Est. tailpipe radius, m: sets where the open end stops reflecting and starts radiating (ka = 1).
const TAIL_RADIUS_M: f64 = 0.03;
/// Est. intake runner plus air box path, m, and the air filter's low-pass corner, Hz.
const INTAKE_M: f64 = 0.45;
const AIR_FILTER_HZ: f64 = 900.0;
/// Est. cylinder pressure and temperature when the exhaust valve opens: closed throttle (no fuel on overrun) to
/// full load.
const P_EVO_CLOSED: f64 = 0.45 * P_ATM;
const P_EVO_FULL: f64 = 4.6 * P_ATM;
const T_EVO_CLOSED: f64 = 750.0;
const T_EVO_FULL: f64 = 1300.0;

/// The baked sound: `cells[rpm_index * LOADS.len() + load_index]`.
pub struct Bank {
    pub cycle_deg: f64,
    pub rpms: Vec<f64>,
    pub cells: Vec<Cell>,
}

pub struct Cell {
    pub left: Vec<f32>,
    pub right: Vec<f32>,
}

impl Bank {
    /// Everything in one array for the browser: `[cycles, cycle_deg, rpm count, load count, rpms…, loads…]`, then
    /// for each cell `[length, left…, right…]`.
    pub fn to_flat(&self) -> Vec<f32> {
        let mut out = vec![
            CYCLES as f32,
            self.cycle_deg as f32,
            self.rpms.len() as f32,
            LOADS.len() as f32,
        ];
        out.extend(self.rpms.iter().map(|&r| r as f32));
        out.extend(LOADS.iter().map(|&l| l as f32));
        for c in &self.cells {
            out.push(c.left.len() as f32);
            out.extend(&c.left);
            out.extend(&c.right);
        }
        out
    }
}

/// A one-way delay line: what goes in comes out `len` samples later.
struct Line {
    buf: Vec<f64>,
    i: usize,
}

impl Line {
    fn new(length_m: f64, c: f64) -> Self {
        let n = (length_m / c * RATE).round().max(1.0) as usize;
        Line {
            buf: vec![0.0; n],
            i: 0,
        }
    }
    fn out(&self) -> f64 {
        self.buf[self.i]
    }
    fn push(&mut self, x: f64) {
        self.buf[self.i] = x;
        self.i = (self.i + 1) % self.buf.len();
    }
}

/// One-pole low-pass.
struct Lp {
    a: f64,
    y: f64,
}

impl Lp {
    fn new(hz: f64) -> Self {
        Lp {
            a: (-TAU * hz.min(RATE * 0.45) / RATE).exp(),
            y: 0.0,
        }
    }
    fn run(&mut self, x: f64) -> f64 {
        self.y = x + self.a * (self.y - x);
        self.y
    }
}

/// Turbulence: noise whose spectrum falls above about 700 Hz, like the eddies in a gas jet, scaled back to unit
/// standard deviation.
struct Turbulence {
    lp: [Lp; 2],
    gain: f64,
}

impl Turbulence {
    const CORNER_HZ: f64 = 700.0;
    fn new() -> Self {
        Turbulence {
            lp: [Lp::new(Self::CORNER_HZ), Lp::new(Self::CORNER_HZ)],
            gain: 1.0,
        }
        .calibrated()
    }
    /// Measure the filtered noise's level once and scale it back to 1.
    fn calibrated(mut self) -> Self {
        let mut seed = 7u32;
        let mut sum = 0.0;
        let n = 48_000;
        for _ in 0..n {
            let mut u = 0.0;
            for _ in 0..3 {
                seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                u += seed as f64 / 4_294_967_296.0;
            }
            let y = self.run((u - 1.5) * 2.0);
            sum += y * y;
        }
        self.gain = (n as f64 / sum).sqrt();
        self.lp = [Lp::new(Self::CORNER_HZ), Lp::new(Self::CORNER_HZ)];
        self
    }
    fn run(&mut self, x: f64) -> f64 {
        let once = self.lp[0].run(x);
        self.lp[1].run(once) * self.gain
    }
}

/// Nonlinear steepening along a pipe: each part of the wave arrives earlier the faster the gas in it moves,
/// by (γ+1)/2 · u · L / c², read from a delay line. The change in arrival time is limited to just under a sample
/// per sample, which is where a real wave would form a shock.
struct Steepening {
    buf: Vec<f64>,
    i: usize,
    advance: f64,
}

impl Steepening {
    const BASE: usize = 96;
    fn new() -> Self {
        Steepening {
            buf: vec![0.0; 256],
            i: 0,
            advance: 0.0,
        }
    }
    fn run(&mut self, x: f64, gas_speed: f64, length_m: f64) -> f64 {
        let n = self.buf.len();
        self.buf[self.i] = x;
        let target = ((GAMMA + 1.0) / 2.0 * gas_speed * length_m / (C_EXHAUST * C_EXHAUST) * RATE)
            .clamp(0.0, Self::BASE as f64 - 2.0);
        self.advance = target.clamp(self.advance - 0.9, self.advance + 0.9);
        let back = Self::BASE as f64 - self.advance;
        let k = back.floor();
        let f = back - k;
        let a = self.buf[(self.i + n - k as usize) % n];
        let b = self.buf[(self.i + n - k as usize - 1) % n];
        self.i = (self.i + 1) % n;
        a + (b - a) * f
    }
}

/// A two-pole resonator (rings when struck), unity gain at its peak.
struct Resonator {
    a1: f64,
    a2: f64,
    g: f64,
    y1: f64,
    y2: f64,
}

impl Resonator {
    fn new(hz: f64, q: f64) -> Self {
        let r = (-PI * hz / q / RATE).exp();
        Resonator {
            a1: 2.0 * r * (TAU * hz / RATE).cos(),
            a2: -r * r,
            g: 1.0 - r,
            y1: 0.0,
            y2: 0.0,
        }
    }
    fn run(&mut self, x: f64) -> f64 {
        let y = self.g * x + self.a1 * self.y1 + self.a2 * self.y2;
        self.y2 = self.y1;
        self.y1 = y;
        y
    }
}

/// An open pipe end: low frequencies reflect inverted, high frequencies radiate. Answers the reflected wave and
/// the volume flow leaving the pipe.
struct OpenEnd {
    lp: Lp,
    loss: f64,
}

impl OpenEnd {
    fn new(radius_m: f64, c: f64, loss: f64) -> Self {
        OpenEnd {
            lp: Lp::new(c / (TAU * radius_m)),
            loss,
        }
    }
    fn run(&mut self, arriving: f64, impedance: f64) -> (f64, f64) {
        let reflected = -(1.0 - self.loss) * self.lp.run(arriving);
        (reflected, (arriving - reflected) / impedance)
    }
}

/// The compressible-flow function ψ of the downstream/upstream pressure ratio, tabulated: the model calls it
/// millions of times per bake.
struct FlowTable {
    critical: f64,
    psi: Vec<f64>,
}

impl FlowTable {
    const N: usize = 4096;
    fn new() -> Self {
        let g = GAMMA;
        let critical = (2.0 / (g + 1.0)).powf(g / (g - 1.0));
        let psi = (0..=Self::N)
            .map(|i| {
                let r = critical + (1.0 - critical) * i as f64 / Self::N as f64;
                (2.0 * g / (g - 1.0) * (r.powf(2.0 / g) - r.powf((g + 1.0) / g)))
                    .max(0.0)
                    .sqrt()
            })
            .collect();
        FlowTable { critical, psi }
    }
    /// Mass flow through an orifice from `p_up` to `p_down`, per unit area and per 1/sqrt(R T_up): choked (constant)
    /// below the critical ratio.
    fn flow(&self, p_up: f64, p_down: f64) -> f64 {
        let r = (p_down / p_up).clamp(self.critical, 1.0);
        let x = (r - self.critical) / (1.0 - self.critical) * Self::N as f64;
        let i = (x as usize).min(Self::N - 1);
        let f = x - i as f64;
        p_up * (self.psi[i] + (self.psi[i + 1] - self.psi[i]) * f)
    }
}

/// Valve or port opening over its event, 0 to 1 at `x` from 0 to 1. A sharper port (a rotary's) opens faster.
fn lift(x: f64, exponent: f64) -> f64 {
    if x <= 0.0 || x >= 1.0 {
        0.0
    } else {
        (PI * x).sin().powf(exponent)
    }
}

struct Cylinder {
    /// Firing angle in the cycle, degrees, without any header lag.
    angle: f64,
    /// Exhaust gas left in the cylinder, kg, and the isentropic reference it expands from.
    mass: f64,
    p_ref: f64,
    rho_ref: f64,
    /// Whether its exhaust valve is open, and the volume flow through it on the last step, m³/s.
    open: bool,
    flow: f64,
    trim: f64,
    runner_out: Line,
    runner_back: Line,
    wall: Lp,
    turb: Turbulence,
    collector: usize,
}

struct Collector {
    tail_out: Line,
    tail_back: Line,
    end: OpenEnd,
    muffler: [Lp; 2],
    last_flow: f64,
    turb: Turbulence,
    steepen: Steepening,
    pan: (f64, f64),
}

struct Model<'a> {
    p: &'a SoundProfile,
    valve_area: f64,
    runner_area: f64,
    collector_area: f64,
    lift_exp: f64,
    muffler_gain: f64,
    volumes: Vec<f64>,
}

impl Model<'_> {
    /// Cylinder volume, m³, from a table every 0.1° (the slider-crank formula is called millions of times).
    fn volume(&self, deg_after_firing: f64) -> f64 {
        let x = deg_after_firing.rem_euclid(360.0) * 10.0;
        let i = x as usize;
        let f = x - i as f64;
        self.volumes[i] + (self.volumes[i + 1] - self.volumes[i]) * f
    }
}

/// Bake the whole grid for an engine.
pub fn bake(p: &SoundProfile) -> Bank {
    bake_grid(p, RPM_POINTS)
}

/// Bake with `points` engine speeds (at least 2).
pub fn bake_grid(p: &SoundProfile, points: usize) -> Bank {
    let lo = p.idle_rpm * 0.9;
    let hi = p.redline_rpm * 1.06;
    let points = points.max(2);
    let rpms_target: Vec<f64> = (0..points)
        // Closer together towards the redline, where the sound changes fastest.
        .map(|i| lo * (hi / lo).powf((i as f64 / (points - 1) as f64).powf(0.8)))
        .collect();
    let mut rpms = Vec::new();
    let mut cells = Vec::new();
    for &rpm in &rpms_target {
        // A whole number of samples for the loop's cycles; the cell's speed is adjusted to match exactly.
        let len = (CYCLES as f64 * p.cycle_deg / (rpm * 6.0) * RATE).round() as usize;
        let actual = CYCLES as f64 * p.cycle_deg / 6.0 / (len as f64 / RATE);
        rpms.push(actual);
        for (j, &load) in LOADS.iter().enumerate() {
            let seed = 0x9e37_79b9 ^ (rpms.len() as u32 * 131 + j as u32);
            cells.push(render(p, actual, load, len, seed));
        }
    }
    // Physically the engine is about 40 dB quieter at idle than at the redline, which would make idle inaudible
    // in a game. Like a recording engineer's compressor, squeeze each loop's level by `LEVEL_COMPRESSION` (in dB)
    // while keeping their order, then one gain for the whole bank.
    let rms: Vec<f64> = cells
        .iter()
        .map(|c| {
            (c.left
                .iter()
                .chain(&c.right)
                .map(|&x| (x as f64).powi(2))
                .sum::<f64>()
                / (2 * c.left.len()) as f64)
                .sqrt()
                .max(1e-12)
        })
        .collect();
    let loudest = rms.iter().cloned().fold(0.0, f64::max);
    for (c, r) in cells.iter_mut().zip(&rms) {
        let g = (r / loudest).powf(-LEVEL_COMPRESSION) as f32;
        c.left
            .iter_mut()
            .chain(c.right.iter_mut())
            .for_each(|x| *x *= g);
    }
    let peak = cells
        .iter()
        .flat_map(|c| c.left.iter().chain(&c.right))
        .fold(0f32, |m, &x| m.max(x.abs()))
        .max(1e-9);
    for c in &mut cells {
        for x in c.left.iter_mut().chain(c.right.iter_mut()) {
            *x *= 0.9 / peak;
        }
    }
    Bank {
        cycle_deg: p.cycle_deg,
        rpms,
        cells,
    }
}

/// Run the model at one speed and throttle and record `len` samples that loop seamlessly.
fn render(p: &SoundProfile, rpm: f64, load: f64, len: usize, mut seed: u32) -> Cell {
    let mut rand = move || {
        seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        seed as f64 / 4_294_967_296.0
    };
    // Roughly normal, mean 0, standard deviation 1 (sum of three uniforms).
    let mut gauss = move || (rand() + rand() + rand() - 1.5) * 2.0;
    let vd = p.cylinder_litres / 1000.0;
    let bore = (4.0 * vd / PI).cbrt();
    let valve_dia = VALVE_DIA_PER_BORE * bore;
    let runner_area = PI / 4.0 * (RUNNER_DIA_PER_BORE * bore).powi(2);
    let twin = p.header == HeaderKind::DualSeparate;
    let per_collector = if twin {
        (p.pulses.len() as f64 / 2.0).max(1.0)
    } else {
        p.pulses.len() as f64
    };
    let m = Model {
        p,

        valve_area: EXHAUST_VALVES * VALVE_CD * PI * valve_dia * 0.25 * valve_dia,
        runner_area,
        // A collector is usually about half the runners' total area.
        collector_area: runner_area * (0.5 * per_collector).max(1.0),
        lift_exp: 2.0 - 2.8 * (p.sharpness - 0.5).max(0.0),
        // Est. a muffler's broadband loss: up to about 14 dB when fully muffled.
        muffler_gain: 1.0 - 0.8 * p.muffling,
        volumes: (0..=3600)
            .map(|i| {
                let t = (i as f64 / 10.0).to_radians();
                let r = ROD_RATIO;
                vd / (COMPRESSION - 1.0)
                    + vd / 2.0 * (r + 1.0 - t.cos() - (r * r - t.sin().powi(2)).sqrt())
            })
            .collect(),
    };
    let z_runner = 0.47 * C_EXHAUST / m.runner_area;
    let z_collector = 0.47 * C_EXHAUST / m.collector_area;
    // The exhaust's quoted resonance is its tail pipe's quarter-wave mode.
    let tail_m = C_EXHAUST / (4.0 * p.resonance_hz.max(20.0));
    let muffler_hz = 450.0 + 7000.0 * (1.0 - p.muffling).powf(1.5);
    let mut collectors: Vec<Collector> = (0..if twin { 2 } else { 1 })
        .map(|k| Collector {
            tail_out: Line::new(tail_m, C_EXHAUST),
            tail_back: Line::new(tail_m, C_EXHAUST),
            end: OpenEnd::new(TAIL_RADIUS_M, C_EXHAUST, 0.05 + 0.25 * p.muffling),
            muffler: [Lp::new(muffler_hz), Lp::new(muffler_hz)],
            last_flow: 0.0,
            turb: Turbulence::new(),
            steepen: Steepening::new(),
            pan: match (twin, k) {
                (false, _) => (1.0, 1.0),
                (true, 0) => (1.0, 0.45),
                _ => (0.45, 1.0),
            },
        })
        .collect();
    let mut cylinders: Vec<Cylinder> = p
        .pulses
        .iter()
        .enumerate()
        .map(|(i, q)| {
            let length = RUNNER_M
                + if q.lag_deg > 0.0 {
                    UNEQUAL_EXTRA_M
                } else {
                    0.0
                };
            Cylinder {
                angle: (q.angle - q.lag_deg).rem_euclid(p.cycle_deg),
                mass: 0.0,
                p_ref: P_ATM,
                rho_ref: 1.0,
                open: false,
                flow: 0.0,
                // Each cylinder breathes a little differently.
                trim: 1.0 + 0.03 * (i as f64 * 2.399 + q.cylinder as f64).sin(),
                runner_out: Line::new(length, C_EXHAUST),
                runner_back: Line::new(length, C_EXHAUST),
                wall: Lp::new(3500.0),
                turb: Turbulence::new(),
                collector: if twin && q.bank == 1 { 1 } else { 0 },
            }
        })
        .collect();
    let mut intake_out = Line::new(INTAKE_M, C_AIR);
    let mut intake_back = Line::new(INTAKE_M, C_AIR);
    let intake_area = PI / 4.0 * (0.06f64).powi(2);
    let z_intake = 1.2 * C_AIR / intake_area;
    let mut intake_end = OpenEnd::new(0.03, C_AIR, 0.35);
    // At high revs and full throttle the induction roar opens up: the air filter's corner rises.
    let air_hz = AIR_FILTER_HZ * (rpm / (0.45 * p.redline_rpm)).clamp(1.0, 2.2).powf(load);
    let mut air_filter = [Lp::new(air_hz), Lp::new(air_hz)];
    let mut intake_last = 0.0;
    let mut intake_wall = Lp::new(1200.0);
    let mut intake_turb = Turbulence::new();
    // Engine speed relative to mid revs (45% of the redline), where the turbulence levels were set by ear. Gas
    // speeds scale with engine speed, and turbulent noise grows faster than the flow, so it fades at idle and
    // roars near the redline.
    let mid = rpm / (0.45 * p.redline_rpm);
    let gas_speed = mid.clamp(0.0, 2.2).powf(1.5);
    let mut clatter = 0.0;
    let mut ring = [Resonator::new(2600.0, 6.0), Resonator::new(6500.0, 9.0)];
    let mut mech = Vec::with_capacity(len * 2);
    // The throttle plate passes more of the intake noise the wider it opens.
    let intake_gain = 0.08 + 0.92 * load;
    let mut smooth = [Lp::new(14_000.0), Lp::new(14_000.0)];

    let deg_per_sample = rpm * 6.0 / RATE;
    let dt = 1.0 / RATE / SUBSTEPS as f64;
    let warm = (len as f64 * WARM_CYCLES as f64 / CYCLES as f64).round() as usize;
    let seam = (SEAM_S * RATE) as usize;
    let total = warm + len + seam;
    // Cycle-to-cycle variation of combustion (coefficient of variation of the pressure): a few percent at full load,
    // more at light load and near idle, more again for a rough-running engine.
    let idle_ness = (1.0 - (rpm - p.idle_rpm) / 2000.0).clamp(0.0, 1.0);
    let cov = ((0.025 + 0.4 * p.roughness) * (1.0 + 1.5 * (1.0 - load)) * (1.0 + 0.6 * idle_ness))
        .min(0.25);
    let p_evo = P_EVO_CLOSED + (P_EVO_FULL - P_EVO_CLOSED) * load;
    let t_evo = T_EVO_CLOSED + (T_EVO_FULL - T_EVO_CLOSED) * load;
    let rho_pipe = P_ATM / (R_GAS * T_PIPE);
    let table = FlowTable::new();
    let n_coll = collectors.len();
    let mut left = Vec::with_capacity(total);
    let mut right = Vec::with_capacity(total);
    let mut arriving = vec![0.0; cylinders.len()];
    let mut sum_area_p = vec![0.0; n_coll];

    for n in 0..total {
        let crank = n as f64 * deg_per_sample;
        let mut intake_flow = 0.0;
        // Valve ends of the runners: the cylinders push gas in, closed valves reflect.
        for c in cylinders.iter_mut() {
            let incoming = c.runner_back.out();
            // A closed valve reflects, losing a little, more at high frequencies (wall and valve-seat losses).
            let reflected = c.wall.run(incoming) * 0.94;
            let mut flow_sum = 0.0;
            for s in 0..SUBSTEPS {
                let at = (crank + deg_per_sample * s as f64 / SUBSTEPS as f64 - c.angle)
                    .rem_euclid(m.p.cycle_deg);
                let x = (at - EVO_DEG).rem_euclid(m.p.cycle_deg);
                let opening = lift(x / EXHAUST_OPEN_DEG, m.lift_exp);
                if x < EXHAUST_OPEN_DEG {
                    if !c.open {
                        // The exhaust valve opens on fresh burnt gas. Combustion varies a little cycle to cycle.
                        c.open = true;
                        let pe = p_evo * c.trim * (1.0 + cov * gauss()).max(0.3);
                        let v = m.volume(at);
                        c.mass = pe * v / (R_GAS * t_evo);
                        c.p_ref = pe;
                        c.rho_ref = c.mass / v;
                    }
                    let v = m.volume(at);
                    let rho = c.mass / v;
                    let pc = c.p_ref * (rho / c.rho_ref).powf(GAMMA);
                    let tc = pc / (rho * R_GAS);
                    let area = m.valve_area * opening;
                    // Solve for the flow implicitly: the runner pressure at the valve includes the wave this flow
                    // sends, and the cylinder pressure is the one left after this step's flow has left.
                    // Pressure at the valve: the arriving wave, its reflection, and the wave this flow sends.
                    // Using the same reflection here as below keeps the valve end passive, so it cannot ring.
                    let base = P_ATM + incoming + reflected;
                    let drain = GAMMA * rho_pipe * dt / c.mass;
                    let k_out = area / (R_GAS * tc).sqrt() / rho_pipe;
                    let k_back = area / (R_GAS * T_PIPE).sqrt() / rho_pipe;
                    let flow_at = |u: f64| {
                        let pr = (base + z_runner * u).max(1000.0);
                        let pc = pc * (1.0 - drain * u).max(0.05);
                        if pc >= pr {
                            k_out * table.flow(pc, pr)
                        } else {
                            -k_back * table.flow(pr, pc)
                        }
                    };
                    // g(u) = flow(u) - u falls as u rises; bracket its root between 0 and the flow with no back
                    // pressure, then close in with the Illinois false-position method.
                    // Start from the last step's flow (it changes little per step) and refine by the secant
                    // method; if that does not settle, fall back to bracketing the root.
                    let tol = |u: f64| 1e-7 + 1e-5 * u.abs();
                    let mut u = c.flow;
                    let mut gu = flow_at(u) - u;
                    let mut v = u + tol(u) * 50.0 + 1e-4;
                    let mut gv = flow_at(v) - v;
                    let mut done = false;
                    for _ in 0..6 {
                        if gv == gu {
                            break;
                        }
                        let w = v - gv * (v - u) / (gv - gu);
                        u = v;
                        gu = gv;
                        v = w;
                        gv = flow_at(v) - v;
                        if (v - u).abs() <= tol(v) {
                            done = true;
                            break;
                        }
                    }
                    let u = if done {
                        v
                    } else {
                        let u0 = flow_at(0.0);
                        let (mut a, mut b) = if u0 >= 0.0 { (0.0, u0) } else { (u0, 0.0) };
                        for _ in 0..40 {
                            let mid = 0.5 * (a + b);
                            if flow_at(mid) > mid {
                                a = mid;
                            } else {
                                b = mid;
                            }
                        }
                        0.5 * (a + b)
                    };
                    c.flow = u;
                    let mdot = u * rho_pipe;
                    c.mass = (c.mass - mdot * dt).max(1e-9);
                    flow_sum += u;
                } else {
                    if c.open {
                        // The exhaust valve seats.
                        clatter += (rpm / p.redline_rpm).powi(2) * (0.7 + 0.6 * rand());
                    }
                    c.open = false;
                    c.flow = 0.0;
                }
                // Intake: the descending piston draws air through the open intake valve.
                let xi = (at - IVO_DEG).rem_euclid(m.p.cycle_deg);
                if xi < INTAKE_OPEN_DEG && xi + deg_per_sample / SUBSTEPS as f64 >= INTAKE_OPEN_DEG
                {
                    clatter += (rpm / p.redline_rpm).powi(2) * (0.7 + 0.6 * rand());
                }
                if xi < INTAKE_OPEN_DEG {
                    let dv = (m.volume(at + 0.5) - m.volume(at - 0.5)) * rpm * 6.0;
                    intake_flow +=
                        dv * (lift(xi / INTAKE_OPEN_DEG, 2.0) * 3.0).min(1.0) / SUBSTEPS as f64;
                }
            }
            let u = flow_sum / SUBSTEPS as f64;
            let u = u * (1.0 + VALVE_TURBULENCE * gas_speed * c.turb.run(gauss()));
            c.runner_out.push(reflected + z_runner * u);
        }
        // Collector junctions: waves scatter by pipe area.
        for (i, c) in cylinders.iter().enumerate() {
            arriving[i] = c.runner_out.out();
        }
        sum_area_p.iter_mut().for_each(|x| *x = 0.0);
        let mut area_sum = vec![0.0; n_coll];
        for (i, c) in cylinders.iter().enumerate() {
            sum_area_p[c.collector] += m.runner_area * arriving[i];
            area_sum[c.collector] += m.runner_area;
        }
        let mut junction = vec![0.0; n_coll];
        for (k, col) in collectors.iter().enumerate() {
            let back = col.tail_back.out();
            junction[k] =
                2.0 * (sum_area_p[k] + m.collector_area * back) / (area_sum[k] + m.collector_area);
        }
        for (i, c) in cylinders.iter_mut().enumerate() {
            c.runner_back.push(junction[c.collector] - arriving[i]);
        }
        let (mut l, mut r) = (0.0, 0.0);
        for (k, col) in collectors.iter_mut().enumerate() {
            let back = col.tail_back.out();
            col.tail_out.push(junction[k] - back);
            let arrive = col.tail_out.out();
            let (reflected, flow) = col.end.run(arrive, z_collector);
            col.tail_back.push(reflected);
            // Jet noise from the tail pipe grows steeply with the gas speed.
            let speed = (flow.abs() / (m.collector_area * 60.0)).min(1.5);
            let flow = flow + flow.abs() * JET_TURBULENCE * speed * col.turb.run(gauss());
            let once = col.muffler[0].run(flow);
            let muffled = col.muffler[1].run(once) * m.muffler_gain;
            // Big pulses steepen on their way down the tail pipe: the high-pressure part travels faster
            // (c + (γ+1)/2·u), so fronts sharpen into the rasp of an engine at full song.
            let muffled = col.steepen.run(muffled, muffled / m.collector_area, tail_m);
            // Radiated pressure follows the rate of change of the flow out of the pipe.
            let radiated = (muffled - col.last_flow) * RATE;
            col.last_flow = muffled;
            l += radiated * col.pan.0;
            r += radiated * col.pan.1;
        }
        // Intake runner: closed at the valves with the piston drawing air, open at the air box.
        let incoming = intake_back.out();
        let intake_flow = intake_flow
            * (1.0 + INTAKE_TURBULENCE * gas_speed * (0.3 + 0.7 * load) * intake_turb.run(gauss()));
        intake_out.push(intake_wall.run(incoming) * 0.75 - z_intake * intake_flow);
        let (reflected, flow) = intake_end.run(intake_out.out(), z_intake);
        intake_back.push(reflected);
        let once = air_filter[0].run(flow);
        let filtered = air_filter[1].run(once) * intake_gain;
        let radiated = (filtered - intake_last) * RATE;
        intake_last = filtered;
        l += radiated;
        r += radiated;
        left.push(smooth[0].run(l));
        right.push(smooth[1].run(r));
        mech.push(ring[0].run(clatter) + 0.6 * ring[1].run(clatter));
        clatter = 0.0;
    }
    // Valvetrain clatter at its level under the exhaust, growing with engine speed.
    let level =
        |x: &[f64]| (x[warm..warm + len].iter().map(|v| v * v).sum::<f64>() / len as f64).sqrt();
    let mech_gain = if level(&mech) > 0.0 {
        level(&left).max(level(&right)) * 10f64.powf(VALVETRAIN_DB / 20.0) / level(&mech)
            * (0.615 * mid.powi(2)).min(1.0)
    } else {
        0.0
    };
    for (i, x) in mech.iter().enumerate() {
        left[i] += x * mech_gain;
        right[i] += x * mech_gain;
    }
    // Reflections off the road and the car's body on the way to the listener.
    let reflect = |x: &[f64]| -> Vec<f64> {
        let mut y = x.to_vec();
        for &(delay, gain) in &REFLECTIONS {
            let d = (delay * RATE).round() as usize;
            for i in d..x.len() {
                y[i] += gain * x[i - d];
            }
        }
        y
    };
    let (left, right) = (reflect(&left), reflect(&right));
    // Keep `len` samples after the warm-up, and fade what comes after the loop into its start, so it joins up.
    let mut cell = Cell {
        left: left[warm..warm + len].iter().map(|&x| x as f32).collect(),
        right: right[warm..warm + len].iter().map(|&x| x as f32).collect(),
    };
    for i in 0..seam {
        let t = i as f32 / seam as f32;
        cell.left[i] = cell.left[i] * t + left[warm + len + i] as f32 * (1.0 - t);
        cell.right[i] = cell.right[i] * t + right[warm + len + i] as f32 * (1.0 - t);
    }
    cell
}
