//! Regression test verifying that rejecting oversized tracks in `Referee::new` uses negligible heap memory.

use std::alloc::{GlobalAlloc, Layout, System};
use std::sync::atomic::{AtomicUsize, Ordering};

struct TrackingAlloc;

static LIVE: AtomicUsize = AtomicUsize::new(0);
static PEAK: AtomicUsize = AtomicUsize::new(0);

unsafe impl GlobalAlloc for TrackingAlloc {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        let ptr = unsafe { System.alloc(layout) };
        if !ptr.is_null() {
            let now = LIVE.fetch_add(layout.size(), Ordering::Relaxed) + layout.size();
            PEAK.fetch_max(now, Ordering::Relaxed);
        }
        ptr
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        LIVE.fetch_sub(layout.size(), Ordering::Relaxed);
        unsafe { System.dealloc(ptr, layout) };
    }

    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        let new_ptr = unsafe { System.realloc(ptr, layout, new_size) };
        if !new_ptr.is_null() {
            if new_size >= layout.size() {
                let diff = new_size - layout.size();
                let now = LIVE.fetch_add(diff, Ordering::Relaxed) + diff;
                PEAK.fetch_max(now, Ordering::Relaxed);
            } else {
                LIVE.fetch_sub(layout.size() - new_size, Ordering::Relaxed);
            }
        }
        new_ptr
    }
}

#[global_allocator]
static ALLOC: TrackingAlloc = TrackingAlloc;

#[test]
fn alternating_extreme_track_uses_under_1_mib_peak_heap() {
    let points: Vec<[f64; 2]> = (0..20)
        .map(|i| {
            if i % 2 == 0 {
                [-20_000.0, -20_000.0]
            } else {
                [20_000.0, 20_000.0]
            }
        })
        .collect();
    let track_json = serde_json::json!({
        "format": apex_spec::TRACK_FORMAT,
        "id": "dos",
        "name": "DoS",
        "width_m": 12.0,
        "control_points": points,
    })
    .to_string();

    let baseline = LIVE.load(Ordering::SeqCst);
    PEAK.store(baseline, Ordering::SeqCst);

    let err = apex_online::Referee::new(&track_json, "fun", 3)
        .err()
        .expect("oversized track must be rejected");
    assert!(err.contains("longer than 50 km"), "{err}");

    let peak_delta = PEAK.load(Ordering::SeqCst).saturating_sub(baseline);
    assert!(
        peak_delta < 1024 * 1024,
        "expected peak heap delta < 1 MiB, got {peak_delta} bytes"
    );
}

#[test]
fn dense_serpentine_track_referee_join_stays_within_bounded_memory() {
    let pairs = 55usize;
    let len: f64 = 240.0;
    let spacing = 8.0;
    let r = spacing * 0.5;
    let mut pts = Vec::new();
    let segs = (len / 30.0).round().max(1.0) as usize;
    for k in 0..pairs {
        let y0 = (2 * k) as f64 * spacing;
        let y1 = (2 * k + 1) as f64 * spacing;
        for j in 0..=segs {
            pts.push([len * (j as f64 / segs as f64), y0]);
        }
        pts.push([len + r, y0 + r]);
        for j in (0..=segs).rev() {
            pts.push([len * (j as f64 / segs as f64), y1]);
        }
        if k + 1 < pairs {
            pts.push([-r, y1 + r]);
        }
    }
    let x_ret = -spacing * 3.0;
    let y_top = (2 * pairs - 1) as f64 * spacing;
    pts.push([x_ret, y_top]);
    let ret_segs = (y_top / 30.0).round().max(1.0) as usize;
    for j in (1..ret_segs).rev() {
        pts.push([x_ret, y_top * (j as f64 / ret_segs as f64)]);
    }
    pts.push([x_ret, 0.0]);
    let json = serde_json::json!({
        "format": apex_spec::TRACK_FORMAT,
        "id": "serpentine",
        "name": "Serpentine",
        "width_m": 4.0,
        "kerb_width_m": 0.0,
        "runoff_m": 60.0,
        "control_points": pts,
    })
    .to_string();

    let baseline = LIVE.load(Ordering::SeqCst);
    PEAK.store(baseline, Ordering::SeqCst);

    let mut referee = apex_online::Referee::new(&json, "fun", 3).unwrap();
    let t = std::time::Instant::now();
    referee.join(1, "p1", "").unwrap();
    assert!(
        t.elapsed().as_millis() < 500,
        "Referee::join took {} ms",
        t.elapsed().as_millis()
    );
    referee.join(2, "p2", "").unwrap();
    referee.start().unwrap();

    let peak_delta = PEAK.load(Ordering::SeqCst).saturating_sub(baseline);
    assert!(
        peak_delta < 10 * 1024 * 1024,
        "expected peak heap delta < 10 MiB, got {peak_delta} bytes"
    );
}
