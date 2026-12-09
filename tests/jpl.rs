//! DE440 through the reduction chain, against JPL Horizons and the Swiss
//! Ephemeris.
//!
//! DE440 (120 MB) isn't in the repository: the `de440_*` tests read it from `ASTROMETRY_DE440`
//! and are skipped without it (`cargo xtask fixtures de440` sets it up, and deletes it again).

use std::collections::BTreeMap;
use std::path::PathBuf;

use astrometry::apparent::apparent;
use astrometry::source::{Body, Builtin, Jpl, Source};

/// DE440, from `ASTROMETRY_DE440` if that's set.
fn de440() -> Option<Jpl> {
    let Some(path) = std::env::var_os("ASTROMETRY_DE440").filter(|p| !p.is_empty()) else {
        eprintln!("skipped: ASTROMETRY_DE440 isn't set");
        return None;
    };
    Some(Jpl::open(PathBuf::from(path)).expect("ASTROMETRY_DE440"))
}

fn rows(file: &str) -> Vec<Vec<String>> {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/data")
        .join(file);
    std::fs::read_to_string(path)
        .unwrap()
        .lines()
        .filter(|l| !l.starts_with('#') && !l.trim().is_empty())
        .map(|l| l.split('\t').map(str::to_string).collect())
        .collect()
}

fn body(name: &str) -> Option<Body> {
    Some(match name {
        "Sun" => Body::Sun,
        "Moon" => Body::Moon,
        "Mercury" => Body::Mercury,
        "Venus" => Body::Venus,
        "MarsBarycenter" => Body::Mars,
        "JupiterBarycenter" => Body::Jupiter,
        "SaturnBarycenter" => Body::Saturn,
        // The outer planets' rows are checked where the feature gives them (CI has it).
        #[cfg(feature = "outer-planets")]
        "UranusBarycenter" => Body::Uranus,
        #[cfg(feature = "outer-planets")]
        "NeptuneBarycenter" => Body::Neptune,
        #[cfg(feature = "outer-planets")]
        "PlutoBarycenter" => Body::Pluto,
        _ => return None,
    })
}

/// The angle between two longitudes, arcseconds, on a great circle at `lat` degrees.
fn arcsec(a: f64, b: f64, lat: f64) -> f64 {
    ((a - b + 540.0).rem_euclid(360.0) - 180.0).abs() * 3600.0 * lat.to_radians().cos()
}

#[derive(Default, Debug)]
struct Worst {
    lon: f64,
    lat: f64,
}

/// The worst differences by body, before Horizons' switch to UTC (1962) and after.
fn compare(
    src: &dyn Source,
    file: &str,
    select: impl Fn(&[String]) -> Option<(Body, f64, f64, f64)>,
) -> BTreeMap<(String, bool), Worst> {
    let mut worst: BTreeMap<(String, bool), Worst> = BTreeMap::new();
    for r in rows(file) {
        let Some((b, jd, lon, lat)) = select(&r) else {
            continue;
        };
        let got = apparent(src, b, jd).unwrap();
        let w = worst
            .entry((format!("{b:?}"), jd >= 2437684.0))
            .or_default();
        w.lon = w.lon.max(arcsec(got.longitude, lon, lat));
        w.lat = w.lat.max((got.latitude - lat).abs() * 3600.0);
    }
    for ((b, modern), w) in &worst {
        println!(
            "{file}: {b:8} {}: longitude {:.4}″, latitude {:.4}″",
            if *modern { "from 1962" } else { "to 1962  " },
            w.lon,
            w.lat
        );
    }
    worst
}

fn against_horizons(src: &dyn Source) {
    let worst = compare(src, "horizons/positions.tsv", |r| {
        let b = body(&r[0])?;
        Some((
            b,
            r[1].parse().ok()?,
            r[2].parse().ok()?,
            r[3].parse().ok()?,
        ))
    });
    let (lon, lat) = worst
        .values()
        .fold((0.0f64, 0.0f64), |(a, b), w| (a.max(w.lon), b.max(w.lat)));
    println!("worst against Horizons: longitude {lon:.4}″, latitude {lat:.4}″");
    // Rows past Horizons' EOP data end move with each rebuild of its EOP file (Dec 2026: at
    // most 0.003″ in position); the tolerance covers that.
    // Horizons' quantity 31 is the IAU76/80 ecliptic of date: corrected to the measured pole
    // from 1962 to the present (where it's 0.048″ from IAU 2006), and outside then the IAU76
    // precession's rate error, about 0.3″ a century, drifts it to ±0.5″ by 1800 and 2200.
    assert!(
        lon < 0.55 && lat < 0.06,
        "longitude {lon:.4}″, latitude {lat:.4}″"
    );
}

/// Against Horizons with its ecliptic taken out: each body's difference less the Sun's at the
/// same instant, which carries the IAU76/80 ecliptic's offset and drift.
fn against_horizons_relative_to_the_sun(src: &dyn Source) {
    let h = rows("horizons/positions.tsv");
    let sun: BTreeMap<String, (f64, f64)> = h
        .iter()
        .filter(|r| r[0] == "Sun")
        .map(|r| (r[1].clone(), (r[2].parse().unwrap(), r[3].parse().unwrap())))
        .collect();
    let d = |a: f64, b: f64| ((a - b + 540.0).rem_euclid(360.0) - 180.0) * 3600.0;
    let mut worst = 0.0f64;
    for r in &h {
        let Some(b) = body(&r[0]).filter(|b| *b != Body::Sun) else {
            continue;
        };
        let jd: f64 = r[1].parse().unwrap();
        let (lon, lat): (f64, f64) = (r[2].parse().unwrap(), r[3].parse().unwrap());
        let got = apparent(src, b, jd).unwrap();
        let s = apparent(src, Body::Sun, jd).unwrap();
        let rel = (d(got.longitude, lon) - d(s.longitude, sun[&r[1]].0)) * lat.to_radians().cos();
        worst = worst.max(rel.abs());
    }
    // The Moon's 0.017″ is the ecliptics' difference again, through its 5° of latitude. Rows
    // past Horizons' EOP data end move with its rebuilds (≤ 0.003″, Dec 2026): covered here.
    println!("worst against Horizons relative to the Sun: longitude {worst:.4}″");
    assert!(worst < 0.03, "{worst:.4}″");
}

fn against_swiss_ephemeris(src: &dyn Source) {
    let worst = compare(src, "swisseph/positions.tsv", |r| {
        if r[0] != "jpl" {
            return None;
        }
        let b = match r[1].as_str() {
            "Mars" => Body::Mars,
            "Jupiter" => Body::Jupiter,
            "Saturn" => Body::Saturn,
            #[cfg(feature = "outer-planets")]
            "Uranus" => Body::Uranus,
            #[cfg(feature = "outer-planets")]
            "Neptune" => Body::Neptune,
            #[cfg(feature = "outer-planets")]
            "Pluto" => Body::Pluto,
            name => body(name)?,
        };
        Some((
            b,
            r[2].parse().ok()?,
            r[3].parse().ok()?,
            r[4].parse().ok()?,
        ))
    });
    let (lon, lat) = worst
        .values()
        .fold((0.0f64, 0.0f64), |(a, b), w| (a.max(w.lon), b.max(w.lat)));
    println!(
        "worst against the Swiss Ephemeris (JPL mode): longitude {lon:.4}″, latitude {lat:.4}″"
    );
    // The same DE440 and the same IAU 2006/2000A reduction.
    assert!(
        lon < 0.005 && lat < 0.005,
        "longitude {lon:.4}″, latitude {lat:.4}″"
    );
}

// DE440 itself, from the file.

#[test]
fn de440_against_horizons() {
    if let Some(src) = de440() {
        against_horizons(&src);
    }
}

#[test]
fn de440_against_horizons_relative_to_the_sun() {
    if let Some(src) = de440() {
        against_horizons_relative_to_the_sun(&src);
    }
}

#[test]
fn de440_against_swiss_ephemeris() {
    if let Some(src) = de440() {
        against_swiss_ephemeris(&src);
    }
}

// The built-in slice of DE440, which needs no file: these run everywhere.

#[test]
fn builtin_against_horizons() {
    against_horizons(&Builtin);
}

#[test]
fn builtin_against_horizons_relative_to_the_sun() {
    against_horizons_relative_to_the_sun(&Builtin);
}

#[test]
fn builtin_against_swiss_ephemeris() {
    against_swiss_ephemeris(&Builtin);
}

// Without the feature the outer planets are "not covered" errors, as is any date beyond the
// slice's, where no theory covers them.
#[test]
fn the_outer_planets_are_errors_where_they_are_not_covered() {
    use astrometry::spk::Error;
    for b in [Body::Uranus, Body::Neptune, Body::Pluto] {
        let beyond = Builtin.state(b, 2_600_000.5);
        assert!(matches!(beyond, Err(Error::NoSegment { center: 0, .. })));
        #[cfg(not(feature = "outer-planets"))]
        assert!(matches!(
            Builtin.state(b, 2_451_545.0),
            Err(Error::NoSegment { center: 0, .. })
        ));
        #[cfg(feature = "outer-planets")]
        assert!(Builtin.state(b, 2_451_545.0).is_ok());
    }
}
