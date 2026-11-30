//! Cold and spin timings of one chart frame: the chart's positions, aspects, houses,
//! declinations and parallels at one instant, as an app recomputes them each frame while a
//! chart is dragged through time.
//!
//! ```text
//! cargo run --release --example spin_timing --features outer-planets            # everything
//! cargo run --release --example spin_timing --features outer-planets -- cold    # fresh processes
//! cargo run --release --example spin_timing --features outer-planets -- spin    # simulated drags
//! cargo run --release --example spin_timing --features outer-planets -- parts   # per call, warm
//! cargo run --release --example spin_timing --features outer-planets -- evals   # ephemeris calls
//! ```
//!
//! With `--frame` anywhere in the arguments, a frame is `chart::frame`'s one pass instead of
//! `positions_in` and `declinations`.
//!
//! `once <date> <zodiac> [jump]` is what `cold` runs in each child process: it prints the
//! microseconds of one frame, the first in the process, or with `jump` the first at that date
//! after a frame at the present.

use std::process::Command;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::Instant;

use astrometry::source::Body;
use astrometry::spk::Error as SpkError;
use astrometry::vector::Vec3;
use horae::chart::{self, Ayanamsa, HouseSystem, Kind, ParallelKind, Point, Zodiac};
use horae::{Builtin, Source, time};
use jiff::civil::date;

const MADISON: (f64, f64) = (43.07, -89.40);
const BUDGET_MS: f64 = 4.0;
const FRAMES: usize = 600;
const PROCESSES: usize = 15;

/// (name, year, month, day): noon UTC.
const DATES: [(&str, i16, i8, i8); 7] = [
    ("1850", 1850, 6, 1),
    ("1926", 1926, 11, 30),
    ("2016", 2016, 11, 30),
    ("now", 2026, 11, 30),
    ("2036", 2036, 11, 30),
    ("2126", 2126, 11, 30),
    ("2190", 2190, 6, 1),
];

fn tt_of(name: &str) -> f64 {
    let (_, y, m, d) = DATES
        .iter()
        .copied()
        .find(|(n, ..)| *n == name)
        .unwrap_or_else(|| panic!("no date {name}"));
    let t = date(y, m, d).at(12, 0, 0, 0).in_tz("UTC").unwrap();
    time::tt(t.timestamp())
}

/// The points an app would ask for: every one this build has.
fn all_points() -> Vec<Point> {
    Point::ALL
        .iter()
        .copied()
        .filter(|p| p.available())
        .collect()
}

fn zodiac_of(name: &str) -> Zodiac {
    match name {
        "tropical" => Zodiac::Tropical,
        "sidereal" => Zodiac::Sidereal(Ayanamsa::Lahiri),
        _ => panic!("zodiac is tropical or sidereal"),
    }
}

/// Whether a frame is `chart::frame`'s one pass (`--frame`) rather than the two calls.
static ONE_PASS: AtomicBool = AtomicBool::new(false);

/// One whole frame, by `positions_in` and `declinations`, or with `--frame` by `chart::frame`.
fn frame(src: &dyn Source, tt: f64, points: &[Point], zodiac: Zodiac, system: HouseSystem) {
    let (lat, lon) = MADISON;
    let (positions, decls) = if ONE_PASS.load(Ordering::Relaxed) {
        let f = chart::frame(src, tt, lat, lon, points, zodiac).unwrap();
        (f.positions, f.declinations)
    } else {
        (
            chart::positions_in(src, tt, lat, lon, points, zodiac).unwrap(),
            chart::declinations(src, tt, lat, lon, points).unwrap(),
        )
    };
    let aspects = chart::aspects(&positions, &Kind::ALL, |_, _, _| Some(8.0));
    let houses = chart::houses(tt, lat, lon, system, zodiac).unwrap();
    let parallels = chart::parallels(&decls, &ParallelKind::ALL, |_, _, _| Some(1.0));
    std::hint::black_box((
        positions.len(),
        aspects.len(),
        houses.cusps[0],
        parallels.len(),
    ));
}

fn micros(since: Instant) -> f64 {
    since.elapsed().as_secs_f64() * 1e6
}

fn pct(sorted: &[f64], p: f64) -> f64 {
    sorted[((sorted.len() - 1) as f64 * p).round() as usize]
}

fn median(v: &mut [f64]) -> f64 {
    v.sort_by(f64::total_cmp);
    pct(v, 0.5)
}

fn flag(us: f64) -> &'static str {
    if us / 1000.0 > BUDGET_MS { " OVER" } else { "" }
}

/// A child process: one cold frame, in microseconds on stdout.
fn once(date: &str, zodiac: &str, jump: bool) {
    let z = zodiac_of(zodiac);
    let points = all_points();
    let src = Builtin;
    if jump {
        let now = all_points();
        frame(&src, tt_of("now"), &now, z, HouseSystem::Placidus);
    }
    let tt = tt_of(date);
    let start = Instant::now();
    frame(&src, tt, &points, z, HouseSystem::Placidus);
    println!("{:.1}", micros(start));
}

fn cold() {
    let exe = std::env::current_exe().unwrap();
    println!("cold: one frame in a fresh process, {PROCESSES} processes, microseconds");
    println!(
        "{:<6} {:<9} {:<6} {:>10} {:>10}",
        "date", "zodiac", "kind", "min", "median"
    );
    for (name, ..) in DATES {
        for zodiac in ["tropical", "sidereal"] {
            for jump in [false, true] {
                if jump && name == "now" {
                    continue;
                }
                let mut v = Vec::new();
                for _ in 0..PROCESSES {
                    let mut c = Command::new(&exe);
                    c.args(["once", name, zodiac]);
                    if jump {
                        c.arg("jump");
                    }
                    if ONE_PASS.load(Ordering::Relaxed) {
                        c.arg("--frame");
                    }
                    let out = c.output().unwrap();
                    assert!(
                        out.status.success(),
                        "{}",
                        String::from_utf8_lossy(&out.stderr)
                    );
                    v.push(
                        String::from_utf8_lossy(&out.stdout)
                            .trim()
                            .parse::<f64>()
                            .unwrap(),
                    );
                }
                let min = v.iter().copied().fold(f64::INFINITY, f64::min);
                let med = median(&mut v);
                println!(
                    "{name:<6} {zodiac:<9} {:<6} {min:>10.1} {med:>10.1}{}",
                    if jump { "jump" } else { "first" },
                    flag(med)
                );
            }
        }
    }
}

fn spin() {
    println!("spin: {FRAMES} frames at 60 fps, per-frame microseconds, after one warm-up frame");
    println!(
        "{:<6} {:<9} {:<10} {:>9} {:>9} {:>9}",
        "date", "zodiac", "rate", "p50", "p99", "max"
    );
    for (name, ..) in DATES {
        let points = all_points();
        for zodiac in ["tropical", "sidereal"] {
            let z = zodiac_of(zodiac);
            for (rate, step) in [("1turn/s", 1.0 / 60.0), ("30d/s", 0.5)] {
                let src = Builtin;
                let mut tt = tt_of(name);
                frame(&src, tt, &points, z, HouseSystem::Placidus);
                let mut v = Vec::with_capacity(FRAMES);
                for _ in 0..FRAMES {
                    tt += step;
                    let start = Instant::now();
                    frame(&src, tt, &points, z, HouseSystem::Placidus);
                    v.push(micros(start));
                }
                v.sort_by(f64::total_cmp);
                println!(
                    "{name:<6} {zodiac:<9} {rate:<10} {:>9.1} {:>9.1} {:>9.1}{}",
                    pct(&v, 0.5),
                    pct(&v, 0.99),
                    v[v.len() - 1],
                    flag(pct(&v, 0.99))
                );
            }
        }
    }
}

/// Warm mean of each call of a frame, microseconds.
fn parts() {
    const N: usize = 300;
    println!("parts: warm mean per call over {N} frames stepping 1/60 day, microseconds, tropical");
    println!(
        "{:<6} {:>10} {:>9} {:>9} {:>9} {:>10} {:>9}",
        "date", "positions", "aspects", "houses", "decls", "parallels", "total"
    );
    let (lat, lon) = MADISON;
    for (name, ..) in DATES {
        let points = all_points();
        let z = Zodiac::Tropical;
        let src = Builtin;
        let mut tt = tt_of(name);
        frame(&src, tt, &points, z, HouseSystem::Placidus);
        let mut sum = [0.0; 5];
        for _ in 0..N {
            tt += 1.0 / 60.0;
            let s = Instant::now();
            let p = chart::positions_in(&src, tt, lat, lon, &points, z).unwrap();
            sum[0] += micros(s);
            let s = Instant::now();
            let a = chart::aspects(&p, &Kind::ALL, |_, _, _| Some(8.0));
            sum[1] += micros(s);
            let s = Instant::now();
            let h = chart::houses(tt, lat, lon, HouseSystem::Placidus, z).unwrap();
            sum[2] += micros(s);
            let s = Instant::now();
            let d = chart::declinations(&src, tt, lat, lon, &points).unwrap();
            sum[3] += micros(s);
            let s = Instant::now();
            let q = chart::parallels(&d, &ParallelKind::ALL, |_, _, _| Some(1.0));
            sum[4] += micros(s);
            std::hint::black_box((a.len(), h.cusps[0], q.len()));
        }
        let m = |i: usize| sum[i] / N as f64;
        println!(
            "{name:<6} {:>10.1} {:>9.1} {:>9.1} {:>9.1} {:>10.1} {:>9.1}",
            m(0),
            m(1),
            m(2),
            m(3),
            m(4),
            sum.iter().sum::<f64>() / N as f64
        );
    }
}

/// A source that counts the states asked of the one it wraps.
struct Counting {
    inner: Builtin,
    calls: AtomicUsize,
}

impl Source for Counting {
    fn state(&self, body: Body, tdb: f64) -> Result<(Vec3, Vec3), SpkError> {
        self.calls.fetch_add(1, Ordering::Relaxed);
        self.inner.state(body, tdb)
    }

    fn state_after(&self, body: Body, tdb: f64, secs: f64) -> Result<(Vec3, Vec3), SpkError> {
        self.calls.fetch_add(1, Ordering::Relaxed);
        self.inner.state_after(body, tdb, secs)
    }
}

fn evals() {
    println!("evals: Source::state / state_after calls per call of a frame, in slice");
    let (lat, lon) = MADISON;
    let src = Counting {
        inner: Builtin,
        calls: AtomicUsize::new(0),
    };
    let points = all_points();
    let tt = tt_of("now");
    let count = |label: &str, f: &dyn Fn()| {
        src.calls.store(0, Ordering::Relaxed);
        f();
        println!("  {label:<22} {}", src.calls.load(Ordering::Relaxed));
    };
    count("positions_in", &|| {
        chart::positions_in(&src, tt, lat, lon, &points, Zodiac::Tropical).unwrap();
    });
    count("declinations", &|| {
        chart::declinations(&src, tt, lat, lon, &points).unwrap();
    });
    count("positions + declin.", &|| {
        chart::positions_in(&src, tt, lat, lon, &points, Zodiac::Tropical).unwrap();
        chart::declinations(&src, tt, lat, lon, &points).unwrap();
    });
}

fn main() {
    let mut args: Vec<String> = std::env::args().skip(1).collect();
    if let Some(i) = args.iter().position(|a| a == "--frame") {
        args.remove(i);
        ONE_PASS.store(true, Ordering::Relaxed);
    }
    match args.first().map(String::as_str) {
        Some("once") => once(&args[1], &args[2], args.get(3).is_some()),
        Some("cold") => cold(),
        Some("spin") => spin(),
        Some("parts") => parts(),
        Some("evals") => evals(),
        None => {
            evals();
            println!();
            parts();
            println!();
            cold();
            println!();
            spin();
        }
        Some(other) => panic!("unknown mode {other}"),
    }
}
