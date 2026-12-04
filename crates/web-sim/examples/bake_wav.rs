//! Bake a vehicle's or part's engine sound and write a few loops as WAV files to listen to:
//! `cargo run --release -p apex-web-sim --example bake_wav -- [engine-part.json] [exhaust-part.json] out-dir`
use apex_web_sim::{bake, sound::SoundProfile};
use std::io::Write;

fn wav(path: &str, l: &[f32], r: &[f32], repeats: usize) {
    let n = l.len() * repeats;
    let mut f = std::fs::File::create(path).unwrap();
    let rate = bake::RATE as u32;
    let mut h = Vec::new();
    h.extend(b"RIFF");
    h.extend(&(36 + n as u32 * 4).to_le_bytes());
    h.extend(b"WAVEfmt ");
    h.extend(&16u32.to_le_bytes());
    h.extend(&1u16.to_le_bytes());
    h.extend(&2u16.to_le_bytes());
    h.extend(&rate.to_le_bytes());
    h.extend(&(rate * 4).to_le_bytes());
    h.extend(&4u16.to_le_bytes());
    h.extend(&16u16.to_le_bytes());
    h.extend(b"data");
    h.extend(&(n as u32 * 4).to_le_bytes());
    for _ in 0..repeats {
        for (a, b) in l.iter().zip(r) {
            h.extend(&((a.clamp(-1.0, 1.0) * 32767.0) as i16).to_le_bytes());
            h.extend(&((b.clamp(-1.0, 1.0) * 32767.0) as i16).to_le_bytes());
        }
    }
    f.write_all(&h).unwrap();
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let out = args.last().cloned().unwrap_or_else(|| ".".into());
    let mut car = apex_spec::parse_vehicle(apex_web_sim::MX5).unwrap();
    for a in &args[..args.len().saturating_sub(1)] {
        let part = apex_spec::parse_part(&std::fs::read_to_string(a).unwrap()).unwrap();
        car.fit(&part);
    }
    let p = SoundProfile::from_spec(&car).unwrap();
    let t = std::time::Instant::now();
    let bank = bake::bake(&p);
    eprintln!("baked {} cells in {:?}", bank.cells.len(), t.elapsed());
    let nl = bake::LOADS.len();
    for (i, rpm) in bank.rpms.iter().enumerate() {
        for (j, load) in bake::LOADS.iter().enumerate() {
            let c = &bank.cells[i * nl + j];
            let rms = (c.left.iter().map(|x| x * x).sum::<f32>() / c.left.len() as f32).sqrt();
            eprintln!(
                "{rpm:6.0} rpm load {load:.1}: {} samples, rms {rms:.3}",
                c.left.len()
            );
        }
    }
    std::fs::create_dir_all(&out).unwrap();
    for i in [0, bank.rpms.len() / 2, bank.rpms.len() - 2] {
        for (j, name) in [(0, "closed"), (nl - 1, "full")] {
            let c = &bank.cells[i * nl + j];
            let reps = (2.0 * bake::RATE / c.left.len() as f64).ceil() as usize;
            let path = format!("{out}/{:05.0}rpm-{name}.wav", bank.rpms[i]);
            wav(&path, &c.left, &c.right, reps);
        }
    }
}
