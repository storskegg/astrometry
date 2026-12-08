//! The declination speeds of the lunar nodes and Lilith against the Swiss Ephemeris (JPL mode,
//! `tests/data/swisseph/declinations.tsv`).

use std::collections::HashMap;
use std::path::PathBuf;

use astrometry::source::Builtin;
use horae::chart::{self, Point};

fn rows() -> Vec<(String, f64, f64)> {
    let path =
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../tests/data/swisseph/declinations.tsv");
    std::fs::read_to_string(path)
        .unwrap()
        .lines()
        .filter(|l| !l.starts_with('#') && !l.is_empty())
        .map(|l| {
            let f: Vec<&str> = l.split('\t').collect();
            (
                f[0].to_string(),
                f[1].parse().unwrap(),
                f[3].parse().unwrap(),
            )
        })
        .collect()
}

fn speeds(tt: f64, points: &[Point]) -> Vec<f64> {
    chart::declinations(&Builtin, tt, 0.0, 0.0, points)
        .unwrap()
        .iter()
        .map(|d| d.speed)
        .collect()
}

#[test]
fn node_and_lilith_declination_speeds_against_swiss_ephemeris() {
    // Worst differences, arcseconds per day, by group.
    let mut worst: HashMap<&str, f64> = HashMap::new();
    let mut n = 0;
    for (name, jd, spd) in rows() {
        let (group, north, south) = match name.as_str() {
            "MeanNode" => (
                "mean node",
                Point::MeanNorthNode,
                Some(Point::MeanSouthNode),
            ),
            "TrueNode" => ("true node", Point::NorthNode, Some(Point::SouthNode)),
            "MeanApogee" => ("mean apogee", Point::Lilith, None),
            _ => continue,
        };
        n += 1;
        let ours = match south {
            Some(s) => {
                let v = speeds(jd, &[north, s]);
                // The South Node is exactly the North Node's opposite.
                assert_eq!(v[1], -v[0], "{group} at {jd}");
                v
            }
            None => speeds(jd, &[north]),
        };
        let e = worst.entry(group).or_insert(0.0);
        *e = e.max((ours[0] - spd).abs() * 3600.0);
    }
    assert!(n >= 3 * 81, "{n} rows");
    let mut keys: Vec<_> = worst.iter().collect();
    keys.sort_by(|a, b| a.0.cmp(b.0));
    for (k, v) in keys {
        println!("{k} speed: {v:.5}″/day");
    }
    // Limits are 1.5 times what was measured: the mean node 0.00145″/day, the true node
    // 0.06713″/day, the mean apogee (Lilith) 0.00245″/day.
    for (k, limit) in [
        ("mean node", 0.0022),
        ("true node", 0.101),
        ("mean apogee", 0.0037),
    ] {
        assert!(worst[k] < limit, "{k}: {:.5}″/day", worst[k]);
    }
}
