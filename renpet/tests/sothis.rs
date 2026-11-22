//! Sirius's heliacal rising against the Swiss Ephemeris' `swe_heliacal_ut`. Its visibility
//! model (atmosphere, the eye) isn't our fixed arcus visionis, so the dates agree to a few days,
//! not exactly.

use renpet::sothis::{Site, VISIBILITY, heliacal_rising};
use renpet::{Builtin, Error};

/// One heliacal row of the fixture: site, mode, year, jd_ut of the start of visibility.
struct Row {
    site: Site,
    year: i32,
    jd: f64,
}

fn rows() -> Vec<Row> {
    let path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../tests/data/swisseph/stars.tsv"
    );
    let text = std::fs::read_to_string(path).expect("the stars fixture");
    text.lines()
        .filter(|l| l.starts_with("heliacal\t"))
        .map(|l| {
            let f: Vec<&str> = l.split('\t').collect();
            Row {
                site: match f[1] {
                    "Luxor" => Site::Luxor,
                    "Heliopolis" => Site::Heliopolis,
                    s => panic!("site {s}"),
                },
                year: f[3].parse().unwrap(),
                jd: f[5].parse().unwrap(),
            }
        })
        .collect()
}

/// Our rising as a Julian date UT.
fn ours(year: i32, site: Site) -> Result<f64, Error> {
    let t = heliacal_rising(&Builtin, year, site, VISIBILITY)?;
    Ok(2440587.5 + t.as_second() as f64 / 86400.0)
}

/// The local mean solar day number of a Julian date UT at `site`.
fn day_of(jd: f64, site: Site) -> f64 {
    (jd + site.lon() / 360.0 + 0.5).floor()
}

#[test]
fn agrees_with_the_swiss_ephemeris_within_three_days() {
    let (mut worst, mut sum, mut n) = (0.0f64, 0.0, 0);
    for r in rows().iter().filter(|r| (1800..=2200).contains(&r.year)) {
        let mine = ours(r.year, r.site).unwrap();
        let d = day_of(mine, r.site) - day_of(r.jd, r.site);
        println!("{:?} {}: {:+} days", r.site, r.year, d);
        assert!(d.abs() <= 3.0, "{:?} {}: {d:+} days", r.site, r.year);
        worst = worst.max(d.abs());
        sum += d;
        n += 1;
    }
    assert!(n > 0);
    println!(
        "against the Swiss Ephemeris, {n} dates: worst {worst} days, mean {:+.2} days",
        sum / f64::from(n)
    );
}

#[test]
fn the_ancient_years_printed() {
    for r in rows().iter().filter(|r| r.year < 0) {
        let mine = ours(r.year, r.site).unwrap();
        println!(
            "{:?} {}: ours {mine:.3}, Swiss {:.3}, {:+} days",
            r.site,
            r.year,
            r.jd,
            day_of(mine, r.site) - day_of(r.jd, r.site)
        );
    }
}
