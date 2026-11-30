//! Timings of the heavier calls, at a fixed instant.

use std::hint::black_box;
use std::time::Duration;

use criterion::{Criterion, criterion_group, criterion_main};
use horae::chart::{self, Ayanamsa, HouseSystem, Kind, ParallelKind, Point, Zodiac};
use horae::{Builtin, Position, hours, moon, resh, time};
use jiff::civil::date;
use jiff::{SignedDuration, Zoned};

const MADISON: (f64, f64) = (43.07, -89.40);
const TROMSO: (f64, f64) = (69.65, 18.96);

fn instant() -> Zoned {
    date(2026, 11, 2)
        .at(15, 0, 0, 0)
        .in_tz("America/Chicago")
        .unwrap()
}

fn benches(c: &mut Criterion) {
    let t = instant();
    let tt = time::tt(t.timestamp());

    let mut group = c.benchmark_group("hours_day");
    group
        .sample_size(10)
        .measurement_time(Duration::from_secs(5));
    for (name, (lat, lon)) in [("madison", MADISON), ("tromso", TROMSO)] {
        group.bench_function(name, |b| {
            b.iter(|| hours::day(&Builtin, black_box(&t), lat, lon).unwrap())
        });
    }
    group.finish();

    let mut group = c.benchmark_group("resh_times");
    group
        .sample_size(10)
        .measurement_time(Duration::from_secs(5));
    let to = t.checked_add(SignedDuration::from_hours(8 * 24)).unwrap();
    group.bench_function("8_days", |b| {
        b.iter(|| resh::times(&Builtin, black_box(&t), &to, MADISON.0, MADISON.1).unwrap())
    });
    group.finish();

    c.bench_function("resh_next_time", |b| {
        b.iter(|| resh::next_time(&Builtin, black_box(&t), MADISON.0, MADISON.1).unwrap())
    });
    c.bench_function("position_all", |b| {
        b.iter(|| Position::all(&Builtin, black_box(tt)).unwrap())
    });
    c.bench_function("moon_course", |b| {
        b.iter(|| moon::course(&Builtin, black_box(tt), t.time_zone()).unwrap())
    });
}

/// The next instant of a spin: a sixtieth of a day on, over and over for ten days.
fn step(tt: f64, k: &mut f64) -> f64 {
    *k = (*k + 1.0) % 600.0;
    tt + *k / 60.0
}

/// One chart frame: positions, aspects, houses, declinations and parallels at one instant.
fn chart_frame(c: &mut Criterion) {
    let (lat, lon) = MADISON;
    let dates = [
        ("1850", date(1850, 6, 1)),
        ("1926", date(1926, 11, 30)),
        ("2016", date(2016, 11, 30)),
        ("now", date(2026, 11, 30)),
        ("2036", date(2036, 11, 30)),
        ("2126", date(2126, 11, 30)),
        ("2190", date(2190, 6, 1)),
    ];
    let mut group = c.benchmark_group("chart_frame");
    group
        .sample_size(10)
        .measurement_time(Duration::from_secs(2));
    for (name, d) in dates {
        let tt = time::tt(d.at(12, 0, 0, 0).in_tz("UTC").unwrap().timestamp());
        let points: Vec<Point> = Point::ALL
            .iter()
            .copied()
            .filter(|p| p.available())
            .collect();
        for (zname, zodiac, system) in [
            ("tropical", Zodiac::Tropical, HouseSystem::Placidus),
            (
                "sidereal",
                Zodiac::Sidereal(Ayanamsa::Lahiri),
                HouseSystem::Placidus,
            ),
            (
                "tropical_whole_sign",
                Zodiac::Tropical,
                HouseSystem::WholeSign,
            ),
        ] {
            group.bench_function(format!("{name}/{zname}/frame"), |b| {
                let mut k = 0.0;
                b.iter(|| {
                    let tt = black_box(step(tt, &mut k));
                    let f = chart::frame(&Builtin, tt, lat, lon, &points, zodiac).unwrap();
                    let a = chart::aspects(&f.positions, &Kind::ALL, |_, _, _| Some(8.0));
                    let h = chart::houses(tt, lat, lon, system, zodiac).unwrap();
                    let q =
                        chart::parallels(&f.declinations, &ParallelKind::ALL, |_, _, _| Some(1.0));
                    black_box((a.len(), h.cusps[0], q.len()))
                })
            });
            group.bench_function(format!("{name}/{zname}"), |b| {
                let mut k = 0.0;
                b.iter(|| {
                    let tt = black_box(step(tt, &mut k));
                    let p = chart::positions_in(&Builtin, tt, lat, lon, &points, zodiac).unwrap();
                    let a = chart::aspects(&p, &Kind::ALL, |_, _, _| Some(8.0));
                    let h = chart::houses(tt, lat, lon, system, zodiac).unwrap();
                    let d = chart::declinations(&Builtin, tt, lat, lon, &points).unwrap();
                    let q = chart::parallels(&d, &ParallelKind::ALL, |_, _, _| Some(1.0));
                    black_box((a.len(), h.cusps[0], q.len()))
                })
            });
        }
    }
    group.finish();

    // The app's two calls at one instant: without the outer planets, then with only them.
    let (outer, rest): (Vec<Point>, Vec<Point>) = Point::ALL
        .iter()
        .copied()
        .filter(|p| p.available())
        .partition(|p| matches!(p, Point::Uranus | Point::Neptune | Point::Pluto));
    let tt = time::tt(
        date(2026, 11, 30)
            .at(12, 0, 0, 0)
            .in_tz("UTC")
            .unwrap()
            .timestamp(),
    );
    let mut group = c.benchmark_group("chart_frame_pair");
    group
        .sample_size(10)
        .measurement_time(Duration::from_secs(2));
    group.bench_function("now/tropical/frame_rest_then_outer", |b| {
        let mut k = 0.0;
        b.iter(|| {
            let tt = black_box(step(tt, &mut k));
            let a = chart::frame(&Builtin, tt, lat, lon, &rest, Zodiac::Tropical).unwrap();
            let o = chart::frame(&Builtin, tt, lat, lon, &outer, Zodiac::Tropical).unwrap();
            black_box((a.positions.len(), o.positions.len()))
        })
    });
    group.finish();
}

criterion_group! {
    name = horae_benches;
    config = Criterion::default().sample_size(10).measurement_time(Duration::from_secs(5));
    targets = benches, chart_frame
}
criterion_main!(horae_benches);
