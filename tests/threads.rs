//! max_threads: output equal for every thread count; no spawn with max_threads = 1; thread peak
//! within max_threads (read from /proc/self/status, so only checked on Linux). One test fn on
//! purpose: other tests would change the thread count.

mod common;

use png::{Format, Limits, Options};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering::SeqCst};

use common::*;

fn threads() -> Option<usize> {
    let s = std::fs::read_to_string("/proc/self/status").ok()?;
    s.lines()
        .find_map(|l| l.strip_prefix("Threads:")?.trim().parse().ok())
}

static PEAK: AtomicUsize = AtomicUsize::new(0);

#[test]
fn max_threads() {
    let (w, h) = (2048u32, 2200u32);
    // 8-bit gray, every filter type, stored blocks: at least 4 MiB of IDAT.
    let data = gray_png(w, h, &[], &[]);
    assert!(data.len() >= 4 << 20);
    let (cancel, o) = (AtomicBool::new(false), Options::default());
    let many = std::thread::available_parallelism().map_or(1, |n| n.get());

    // Sampler thread; it is part of every baseline below.
    let stop = AtomicBool::new(false);
    let mut reference: Option<Vec<u8>> = None;
    std::thread::scope(|s| {
        s.spawn(|| {
            while !stop.load(SeqCst) {
                if let Some(t) = threads() {
                    PEAK.fetch_max(t, SeqCst);
                }
                std::thread::sleep(std::time::Duration::from_micros(200));
            }
        });
        for n in [1usize, 2, 4, many] {
            let l = Limits {
                max_threads: n,
                ..Limits::default()
            };
            let base = threads();
            PEAK.store(base.unwrap_or(0), SeqCst);
            let mut last = None;
            for _ in 0..10 {
                last = Some(png::decode(&data, Format::Native, &o, &l, &cancel).unwrap());
            }
            let peak = PEAK.load(SeqCst);
            let (info, out) = last.unwrap();
            assert_eq!(out.len(), (w * h) as usize);
            assert_eq!((info.header.width, info.header.height), (w, h));
            match &reference {
                None => reference = Some(out),
                Some(r) => assert!(*r == out, "output differs for max_threads {n}"),
            }
            if let Some(base) = base {
                assert!(
                    peak < base + n,
                    "max_threads {n}: peak {peak} threads, baseline {base}"
                );
            }
        }
        stop.store(true, SeqCst);
    });
}
