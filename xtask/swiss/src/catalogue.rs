//! What the `stars` mode makes without the library: the fixed-star file it gives the Swiss
//! Ephemeris, from `data/stars.tsv`, and the fixture's header. Nothing here calls the library,
//! so xtask's tests build this file too, without its source.
//!
//! The Swiss Ephemeris is given the crate's own catalogue through a fixed-star file written into
//! its data directory, so the comparison tests the reduction and not the catalogue. The file's
//! format and units are those of the Swiss Ephemeris documentation (swisseph.htm and
//! swephprg.htm, "Fixed stars"): name, nomenclature name, equinox, right ascension h,m,s,
//! declination d,m,s, proper motion in right ascension (times cos δ) and in declination in
//! mas/yr, radial velocity in km/s, parallax in mas, magnitude, DM zone and number. Its
//! coordinates are at epoch J2000, so each catalogue row is first carried to J2000, by the
//! rigorous space motion (a straight line in space), which keeps the star the same.

use std::collections::HashMap;
use std::f64::consts::PI;
use std::fmt::Write as _;

/// The atmosphere of the heliacal risings: pressure (mbar), temperature (deg C), relative
/// humidity (%), meteorological range (km; 0: from the first three).
pub const ATMOSPHERE: [f64; 4] = [1013.25, 25.0, 20.0, 0.0];
/// Their observer: age, Snellen ratio, then the values for optical instruments (none).
pub const OBSERVER: [f64; 6] = [36.0, 1.0, 1.0, 1.0, 0.0, 0.0];

const ARCSEC: f64 = PI / 180.0 / 3600.0;
const AU_KM: f64 = 149597870.7;
const J2000: f64 = 2451545.0;
/// The Hipparcos number of Sirius, the star the fixture is of.
const SIRIUS: &str = "32349";

/// A catalogue row's astrometry: degrees, mas/yr (right ascension's times cos δ), km/s, mas and
/// the TT Julian date it holds at.
struct Astrometry {
    ra: f64,
    dec: f64,
    pm_ra: f64,
    pm_dec: f64,
    rv: f64,
    parallax: f64,
    epoch: f64,
}

fn dot(a: [f64; 3], b: [f64; 3]) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

/// The unit vectors towards `(ra, dec)` (radians), and east and north there.
fn axes(ra: f64, dec: f64) -> [[f64; 3]; 3] {
    [
        [dec.cos() * ra.cos(), dec.cos() * ra.sin(), dec.sin()],
        [-ra.sin(), ra.cos(), 0.0],
        [-ra.cos() * dec.sin(), -ra.sin() * dec.sin(), dec.cos()],
    ]
}

/// `row` carried to J2000.
fn to_j2000(row: &Astrometry) -> Astrometry {
    let [r0, east, north] = axes(row.ra.to_radians(), row.dec.to_radians());
    let per_day = 1e-3 * ARCSEC / 365.25;
    let plx_rad = row.parallax * 1e-3 * ARCSEC;
    // Position and velocity in units of the distance at the epoch (and per day).
    let v: [f64; 3] = std::array::from_fn(|i| {
        per_day * (row.pm_ra * east[i] + row.pm_dec * north[i])
            + row.rv * 86400.0 / AU_KM * plx_rad * r0[i]
    });
    let s: [f64; 3] = std::array::from_fn(|i| r0[i] + (J2000 - row.epoch) * v[i]);
    let k = dot(s, s).sqrt();
    let r1 = s.map(|x| x / k);
    let ra = r1[1].atan2(r1[0]).rem_euclid(2.0 * PI);
    let dec = r1[2].asin();
    let [_, east, north] = axes(ra, dec);
    // Degrees by division, as the fixture was first defined (`to_degrees` multiplies, which
    // can differ in the last bit).
    let degrees = |x: f64| x / (PI / 180.0);
    Astrometry {
        ra: degrees(ra),
        dec: degrees(dec),
        pm_ra: dot(v, east) / k / per_day,
        pm_dec: dot(v, north) / k / per_day,
        rv: dot(v, r1) / plx_rad * AU_KM / 86400.0,
        parallax: row.parallax / k,
        epoch: J2000,
    }
}

/// `a` (not negative) as whole units, minutes and seconds of the fixed-star file.
fn sexagesimal(a: f64) -> String {
    let m = (a - a.trunc()) * 60.0;
    let s = (m - m.trunc()) * 60.0;
    format!("{:02},{:02},{s:012.9}", a.trunc() as i64, m.trunc() as i64)
}

/// A right ascension in degrees as hours, minutes, seconds.
fn hms(deg: f64) -> String {
    sexagesimal(deg / 15.0)
}

/// A declination in degrees as degrees, minutes, seconds, with its sign.
fn dms(deg: f64) -> String {
    let sign = if deg < 0.0 { "-" } else { "" };
    format!("{sign}{}", sexagesimal(deg.abs()))
}

/// The fixed-star file for every row of the catalogue `text` (the text of `data/stars.tsv`),
/// and Sirius's name in it.
pub fn sefstars(text: &str) -> Result<(String, String), String> {
    let mut lines = text
        .lines()
        .filter(|l| !l.trim().is_empty() && !l.starts_with('#'));
    let header: Vec<&str> = lines
        .next()
        .ok_or("stars catalogue: no header")?
        .split('\t')
        .collect();
    let mut file = String::new();
    let mut sirius = None;
    for line in lines {
        let row: HashMap<&str, &str> = header.iter().copied().zip(line.split('\t')).collect();
        let field = |name: &str| {
            row.get(name)
                .copied()
                .ok_or_else(|| format!("stars catalogue: no {name} in {line:?}"))
        };
        let number = |name: &str| -> Result<f64, String> {
            field(name)?
                .trim()
                .parse()
                .map_err(|e| format!("stars catalogue: {name} in {line:?}: {e}"))
        };
        let (name, hip) = (field("name")?, field("hip")?);
        if hip == SIRIUS && sirius.is_none() {
            sirius = Some(name.to_string());
        }
        let j = to_j2000(&Astrometry {
            ra: number("ra")?,
            dec: number("dec")?,
            pm_ra: number("pm_ra")?,
            pm_dec: number("pm_dec")?,
            rv: number("rv")?,
            parallax: number("parallax")?,
            epoch: number("epoch")?,
        });
        writeln!(
            file,
            "{name},HIP{hip},ICRS,{},{},{:.9},{:.9},{:.9},{:.9},0.0,0,0",
            hms(j.ra),
            dms(j.dec),
            j.pm_ra,
            j.pm_dec,
            j.rv,
            j.parallax
        )
        .unwrap();
    }
    let sirius = sirius.ok_or("stars catalogue: no Sirius (HIP 32349)")?;
    Ok((file, sirius))
}

/// The fixture's header, for library `version` and the star `star`.
pub fn header(version: &str, star: &str) -> String {
    let [pressure, temperature, humidity, range] = ATMOSPHERE;
    let [age, snellen, ..] = OBSERVER;
    format!(
        "# Swiss Ephemeris {version}, fixed star {star}, from the crate's own catalogue (data/stars.tsv).\n\
         # Made by `cargo xtask fixtures stars`; don't edit.\n\
         # Mode jpl reads JPL DE440; swiss reads the Swiss Ephemeris' own files (before 1550,\n\
         # where DE440 does not reach).\n\
         # apparent: mode, jd_tt, right ascension, declination (of date, true equator and\n\
         #   equinox), ecliptic longitude, latitude (of date), degrees.\n\
         # icrs: mode, jd_tt, right ascension, declination, degrees: the apparent direction in\n\
         #   the axes of the ICRS (flags J2000 and ICRS: no precession or nutation), with light\n\
         #   deflection and aberration. It tests the reduction from the catalogue alone; the\n\
         #   positions of date also rest on the precession and nutation models, which the Swiss\n\
         #   Ephemeris sets itself (Vondrak 2011 and IAU 2000B by default).\n\
         # rise, set: site, jd_ut at which the search starts, jd_ut of the event; the star's\n\
         #   centre on the geometric horizon (no refraction), geocentric, mode as above.\n\
         #   Sites: Luxor 25.6995 N 32.6391 E 76 m; Heliopolis 30.1293 N 31.3075 E 25 m.\n\
         # heliacal: site, mode, astronomical year (Julian calendar before 1583), jd_ut at which the\n\
         #   search starts (1 January 0h UT), heliacal rising: start of visibility, optimum,\n\
         #   end (jd_ut), after the parameters used, which are:\n\
         # heliacal parameters: atmosphere pressure {pressure:.2} mbar, temperature {temperature:.1} C, relative\n\
         # humidity {humidity:.0} %, meteorological range {range:.0} (computed from those); observer age {age:.0},\n\
         # Snellen ratio {snellen:.0}, naked eye; flags: ephemeris mode, HELFLAG_VISLIM_NOMOON (the Moon\n\
         # not counted as a disturbance, so the date is the epoch's, not the year's); event\n\
         # HELIACAL_RISING.\n"
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    const CATALOGUE: &str = include_str!("../../../data/stars.tsv");
    const FIXTURE: &str = include_str!("../../../tests/data/swisseph/stars.tsv");

    /// The expected line is what the earlier Python script's functions gave for the same file.
    #[test]
    fn the_fixed_star_file_is_the_catalogue_at_j2000() {
        let (file, star) = sefstars(CATALOGUE).unwrap();
        assert_eq!(star, "Sirius");
        assert_eq!(
            file,
            "Sirius,HIP32349,ICRS,06,45,08.917286548,-16,42,58.017061616,-546.038887824,\
             -1223.111853960,-5.499048594,379.217077083,0.0,0,0\n"
        );
    }

    #[test]
    fn a_catalogue_without_sirius_or_a_column_is_refused() {
        let header = "hip\tra\tdec\tpm_ra\tpm_dec\tparallax\trv\tepoch\tname";
        let other = format!("{header}\n1\t0\t0\t0\t0\t1\t0\t2451545.0\tOther\n");
        assert!(sefstars(&other).unwrap_err().contains("no Sirius"));
        let short = format!("{header}\n32349\t0\t0\n");
        assert!(sefstars(&short).unwrap_err().contains("no name"));
        assert!(sefstars("# only a comment\n").is_err());
    }

    #[test]
    fn sexagesimal_keeps_the_sign_and_pads() {
        assert_eq!(hms(15.0), "01,00,00.000000000");
        assert_eq!(dms(-0.5), "-00,30,00.000000000");
        assert_eq!(dms(-16.999999999999999), "-17,00,00.000000000");
        assert_eq!(hms(359.9999999999), "23,59,59.999999976");
    }

    #[test]
    fn the_header_is_the_committed_fixtures() {
        let committed: String = FIXTURE
            .lines()
            .take_while(|l| l.starts_with('#'))
            .map(|l| format!("{l}\n"))
            .collect();
        assert_eq!(header("2.10.03", "Sirius"), committed);
    }
}
