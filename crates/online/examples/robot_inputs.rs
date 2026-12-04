//! Print a robot's packed inputs for N laps of the test loop as a JSON array (default 1 lap), for driving the
//! server from a script: `cargo run --release -p apex-online --example robot_inputs -- 1 > laps.json`.

#[path = "../tests/common/robot.rs"]
mod robot;

fn main() {
    let laps = std::env::args()
        .nth(1)
        .and_then(|a| a.parse().ok())
        .unwrap_or(1);
    let (inputs, times) = robot::drive(laps);
    eprintln!("{} ticks, laps {times:?}", inputs.len());
    println!("{}", serde_json::to_string(&inputs).unwrap());
}
