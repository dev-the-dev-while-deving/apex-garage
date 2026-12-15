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
