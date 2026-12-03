//! Vehicle physics: tyres, drivetrain, load transfer, aero, brakes, and the energy ledger.
//! See `docs/PLAN.md`, Step 1.

/// Physics modes the game offers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    /// Raw physics, checked against real-world data.
    Realistic,
    /// Assists and forgiving grip.
    Fun,
    /// Realistic physics with every parameter editable live.
    Sandbox,
}
