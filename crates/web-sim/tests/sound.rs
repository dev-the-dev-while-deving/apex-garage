use apex_spec::{Component, EngineLayout, HeaderKind, Provenance, Q};
use apex_web_sim::sound::SoundProfile;

fn est<T>(v: T) -> Q<T> {
    Q {
        v,
        prov: Provenance::Estimated("test".into()),
    }
}

fn mx5() -> apex_spec::Vehicle {
    apex_spec::parse_vehicle(apex_web_sim::MX5).unwrap()
}

fn with_engine(
    layout: EngineLayout,
    order: Vec<u32>,
    bank: Option<f64>,
    header: HeaderKind,
) -> apex_spec::Vehicle {
    let mut v = mx5();
    for c in &mut v.components {
        match c {
            Component::Engine {
                cylinders,
                layout: l,
                firing_order,
                bank_angle_deg,
                ..
            } => {
                *cylinders = Some(est(order.len() as u32));
                *l = Some(est(layout));
                *firing_order = Some(est(order.clone()));
                *bank_angle_deg = bank.map(est);
            }
            Component::Exhaust { header: h, .. } => *h = est(header),
            _ => {}
        }
    }
    v
}

#[test]
fn the_mx5_four_fires_every_180_degrees() {
    let p = SoundProfile::from_spec(&mx5()).unwrap();
    assert_eq!(p.cylinders, 4);
    assert_eq!(p.pipe_gaps(0), (180.0, 180.0));
    // 4 cylinders at 6000 rpm: 200 pulses a second.
    assert!((p.firing_hz(6000.0) - 200.0).abs() < 1e-9);
}

#[test]
fn a_cross_plane_v8_is_even_overall_but_lumpy_per_bank() {
    // GM small-block order; odd cylinders on the left bank.
    let order = vec![1, 8, 4, 3, 6, 5, 7, 2];
    let merged = SoundProfile::from_spec(&with_engine(
        EngineLayout::V,
        order.clone(),
        Some(90.0),
        HeaderKind::EqualLength,
    ))
    .unwrap();
    assert_eq!(merged.pipe_gaps(0), (90.0, 90.0));
    let dual = SoundProfile::from_spec(&with_engine(
        EngineLayout::V,
        order,
        Some(90.0),
        HeaderKind::DualSeparate,
    ))
    .unwrap();
    let (big, small) = dual.pipe_gaps(-1);
    assert!(
        big > small + 1.0,
        "left bank gaps {big} vs {small} should be uneven"
    );
}

#[test]
fn a_v10_and_a_v8_have_different_beats() {
    let v10 = SoundProfile::from_spec(&with_engine(
        EngineLayout::V,
        vec![1, 6, 5, 10, 2, 7, 3, 8, 4, 9],
        Some(90.0),
        HeaderKind::EqualLength,
    ))
    .unwrap();
    assert_eq!(v10.pipe_gaps(0), (72.0, 72.0));
    assert!((v10.firing_hz(8000.0) - 666.666).abs() < 0.01);
}

#[test]
fn unequal_headers_bunch_a_flat_fours_pulses() {
    let p = SoundProfile::from_spec(&with_engine(
        EngineLayout::Flat,
        vec![1, 3, 2, 4],
        Some(180.0),
        HeaderKind::UnequalLength,
    ))
    .unwrap();
    let (big, small) = p.pipe_gaps(0);
    assert!(big > small + 30.0, "{big} vs {small}");
}

#[test]
fn a_rotary_fires_once_per_rotor_per_turn() {
    let p = SoundProfile::from_spec(&with_engine(
        EngineLayout::Rotary,
        vec![1, 2],
        None,
        HeaderKind::EqualLength,
    ))
    .unwrap();
    assert_eq!(p.cycle_deg, 360.0);
    // Two rotors at 9000 rpm: 300 pulses a second, like a four-cylinder at the same rpm.
    assert!((p.firing_hz(9000.0) - 300.0).abs() < 1e-9);
    assert!(p.sharpness > 0.9);
}
