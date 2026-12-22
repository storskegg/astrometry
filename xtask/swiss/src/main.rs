//! Swiss Ephemeris reference numbers for the astrometry crate's tests: the positions, the house
//! cusps and ayanamsas, the declinations, and the fixed star Sirius.
//!
//! Run by `cargo xtask fixtures`, which builds this against the Swiss Ephemeris' C source
//! (pinned and hash-checked, unpacked under `target/swisseph`; see `build.rs`) and deletes
//! everything afterwards. The Swiss Ephemeris is AGPL-3.0, so its code never enters the
//! repository; only these numbers do.
//!
//! `swiss-driver MODE JPL EPHE INSTANTS OUT [CATALOGUE]`: `MODE` is `positions`, `houses`,
//! `declinations` or `stars`; `JPL` the JPL DE440 file, `EPHE` the Swiss Ephemeris data
//! directory, `INSTANTS` the instants file (one TT Julian date per line), `OUT` the output file
//! and `CATALOGUE` (`stars` only) `data/stars.tsv`.

mod catalogue;

use std::ffi::{CStr, CString, c_char, c_int};
use std::fmt::Write as _;
use std::path::Path;

type Result<T = ()> = std::result::Result<T, String>;

unsafe extern "C" {
    fn swe_version(buf: *mut c_char) -> *mut c_char;
    fn swe_set_ephe_path(path: *const c_char);
    fn swe_set_jpl_file(fname: *const c_char);
    fn swe_calc(tjd: f64, ipl: c_int, iflag: i32, xx: *mut f64, serr: *mut c_char) -> i32;
    fn swe_julday(year: c_int, month: c_int, day: c_int, hour: f64, gregflag: c_int) -> f64;
    fn swe_deltat(tjd: f64) -> f64;
    fn swe_houses_armc(
        armc: f64,
        geolat: f64,
        eps: f64,
        hsys: c_int,
        cusps: *mut f64,
        ascmc: *mut f64,
    ) -> c_int;
    fn swe_set_sid_mode(sid_mode: i32, t0: f64, ayan_t0: f64);
    fn swe_get_ayanamsa_ex(tjd_et: f64, iflag: i32, daya: *mut f64, serr: *mut c_char) -> i32;
    fn swe_fixstar2(
        star: *mut c_char,
        tjd: f64,
        iflag: i32,
        xx: *mut f64,
        serr: *mut c_char,
    ) -> i32;
    fn swe_rise_trans(
        tjd_ut: f64,
        ipl: i32,
        starname: *mut c_char,
        epheflag: i32,
        rsmi: i32,
        geopos: *mut f64,
        atpress: f64,
        attemp: f64,
        tret: *mut f64,
        serr: *mut c_char,
    ) -> i32;
    fn swe_heliacal_ut(
        tjdstart_ut: f64,
        geopos: *mut f64,
        datm: *mut f64,
        dobs: *mut f64,
        object_name: *mut c_char,
        type_event: i32,
        iflag: i32,
        dret: *mut f64,
        serr: *mut c_char,
    ) -> i32;
}

// From swephexp.h.
const SUN: c_int = 0;
const MOON: c_int = 1;
const MERCURY: c_int = 2;
const VENUS: c_int = 3;
const MARS: c_int = 4;
const JUPITER: c_int = 5;
const SATURN: c_int = 6;
const URANUS: c_int = 7;
const NEPTUNE: c_int = 8;
const PLUTO: c_int = 9;
const MEAN_NODE: c_int = 10;
const TRUE_NODE: c_int = 11;
const MEAN_APOG: c_int = 12;
const FLG_JPLEPH: i32 = 1;
const FLG_SWIEPH: i32 = 2;
const FLG_NONUT: i32 = 64;
const FLG_SPEED: i32 = 256;
const FLG_EQUATORIAL: i32 = 2 * 1024;
const FLG_SIDEREAL: i32 = 64 * 1024;
const SIDM_FAGAN_BRADLEY: i32 = 0;
const SIDM_LAHIRI: i32 = 1;
const GREG_CAL: c_int = 1;
const JUL_CAL: c_int = 0;
const FLG_J2000: i32 = 32;
const FLG_ICRS: i32 = 128 * 1024;
const CALC_RISE: i32 = 1;
const CALC_SET: i32 = 2;
const BIT_DISC_CENTER: i32 = 256;
const BIT_NO_REFRACTION: i32 = 512;
const HELIACAL_RISING: i32 = 1;
const HELFLAG_VISLIM_NOMOON: i32 = 1 << 13;

/// Twice `SE_MAX_STNAME` (256) and the NUL: what the library may write back into a star's name,
/// which it expands to name and nomenclature name.
const STAR_BUF: usize = 2 * 256 + 1;

/// The sites of the rising, setting and heliacal rows: name, longitude, latitude, height (m).
const SITES: [(&str, f64, f64, f64); 2] = [
    ("Luxor", 32.6391, 25.6995, 76.0),
    ("Heliopolis", 31.3075, 30.1293, 25.0),
];

const BODIES: [(&str, c_int); 13] = [
    ("Sun", SUN),
    ("Moon", MOON),
    ("Mercury", MERCURY),
    ("Venus", VENUS),
    ("Mars", MARS),
    ("Jupiter", JUPITER),
    ("Saturn", SATURN),
    ("Uranus", URANUS),
    ("Neptune", NEPTUNE),
    ("Pluto", PLUTO),
    ("MeanNode", MEAN_NODE),
    ("TrueNode", TRUE_NODE),
    ("MeanApogee", MEAN_APOG),
];

/// The nodes and the apogee are computed from the Moon's theory, not read from an ephemeris
/// file, so the flags a result comes back with don't say which file it used.
fn is_node_or_apogee(body: c_int) -> bool {
    matches!(body, MEAN_NODE | TRUE_NODE | MEAN_APOG)
}

fn serr_text(serr: &[c_char]) -> String {
    // SAFETY: the buffer was zeroed and the library writes a NUL-terminated string into it.
    let text = unsafe { CStr::from_ptr(serr.as_ptr()) };
    text.to_string_lossy().into_owned()
}

/// `swe_calc`: the six values and the returned flags.
fn calc(jd: f64, body: c_int, flags: i32) -> Result<([f64; 6], i32)> {
    let mut xx = [0.0; 6];
    let mut serr: [c_char; 256] = [0; 256];
    // SAFETY: `xx` holds the six doubles `swe_calc` writes and `serr` the 256 bytes it may.
    let ret = unsafe { swe_calc(jd, body, flags, xx.as_mut_ptr(), serr.as_mut_ptr()) };
    if ret < 0 {
        return Err(format!("calc: {}", serr_text(&serr)));
    }
    Ok((xx, ret))
}

fn julday(year: i32, month: i32, day: i32, hour: f64, calendar: c_int) -> f64 {
    // SAFETY: plain numbers in and out.
    unsafe { swe_julday(year, month, day, hour, calendar) }
}

/// `swe_get_ayanamsa_ex`: the ayanamsa, in degrees.
fn ayanamsa(jd: f64, flags: i32) -> Result<f64> {
    let mut daya = 0.0;
    let mut serr: [c_char; 256] = [0; 256];
    // SAFETY: `daya` and the 256-byte `serr` are what the function writes to.
    let ret = unsafe { swe_get_ayanamsa_ex(jd, flags, &mut daya, serr.as_mut_ptr()) };
    if ret < 0 {
        return Err(format!("get_ayanamsa_ex: {}", serr_text(&serr)));
    }
    Ok(daya)
}

fn version() -> String {
    let mut buf: [c_char; 256] = [0; 256];
    // SAFETY: `swe_version` writes at most a short NUL-terminated string into the buffer.
    unsafe { swe_version(buf.as_mut_ptr()) };
    serr_text(&buf)
}

fn c_path(p: &str) -> Result<CString> {
    CString::new(p).map_err(|e| format!("{p:?}: {e}"))
}

/// Points the library at its data directory and the JPL file, which it looks up by name there.
fn setup(jpl: &str, ephe: &str) -> Result {
    let ephe = c_path(ephe)?;
    let name = Path::new(jpl)
        .file_name()
        .and_then(|n| n.to_str())
        .ok_or_else(|| format!("{jpl:?}: no file name"))?;
    let name = c_path(name)?;
    // SAFETY: both are NUL-terminated and live through the calls; the library copies them.
    unsafe {
        swe_set_ephe_path(ephe.as_ptr());
        swe_set_jpl_file(name.as_ptr());
    }
    Ok(())
}

/// The non-blank lines of the instants file, as numbers.
fn read_instants(path: &str) -> Result<Vec<f64>> {
    let text = std::fs::read_to_string(path).map_err(|e| format!("{path}: {e}"))?;
    text.lines()
        .filter(|l| !l.trim().is_empty())
        .map(|l| l.trim().parse().map_err(|e| format!("{path}: {l:?}: {e}")))
        .collect()
}

fn positions(jds: &[f64]) -> Result<String> {
    let mut out = String::new();
    write!(
        out,
        "# Swiss Ephemeris {} apparent geocentric positions at TT instants, ecliptic of date:\n\
         # longitude, latitude (degrees), distance (au), speed in longitude (degrees/day).\n\
         # Mode jpl reads JPL DE440; swiss reads its own files. Made by `cargo xtask fixtures`;\n\
         # don't edit.\n# mode\tbody\tjd_tt\tlon\tlat\tdist\tspeed\n",
        version()
    )
    .unwrap();
    for (mode, flag) in [("jpl", FLG_JPLEPH), ("swiss", FLG_SWIEPH)] {
        for (name, body) in BODIES {
            for &jd in jds {
                let ([lon, lat, dist, speed, _, _], ret) = calc(jd, body, flag | FLG_SPEED)?;
                if (ret & flag) != flag && !is_node_or_apogee(body) {
                    return Err(format!(
                        "{mode} {name} at {jd}: fell back from {mode} (flags {ret:#x})"
                    ));
                }
                writeln!(
                    out,
                    "{mode}\t{name}\t{jd:.9}\t{lon:.10}\t{lat:.10}\t{dist:.12}\t{speed:.10}"
                )
                .unwrap();
            }
        }
    }
    out.push_str("# Swiss Ephemeris ΔT (TT - UT), seconds, on the first of each month at 0h UT\n");
    for year in 1800..=2200 {
        for month in 1..=12 {
            let jd = julday(year, month, 1, 0.0, GREG_CAL);
            // SAFETY: plain numbers in and out.
            let dt = unsafe { swe_deltat(jd) } * 86400.0;
            writeln!(out, "deltat\t{year}\t{month}\t{dt:.6}").unwrap();
        }
    }

    // Events, by bisection on the Swiss Ephemeris' own apparent longitudes (JPL mode): new and
    // full moons, and the Moon's ingresses into signs, to about a millisecond.
    let lon = |jd: f64, body: c_int| -> Result<f64> { Ok(calc(jd, body, FLG_JPLEPH)?.0[0]) };
    let elong = |jd: f64| -> Result<f64> { Ok(wrap(lon(jd, MOON)? - lon(jd, SUN)?)) };
    out.push_str("# Events (TT), by bisection on the Swiss Ephemeris' JPL-mode longitudes\n");
    // 2026; 1850 Jan-Mar; 2150 Jan-Mar.
    let spans = [
        (2461041.5, 2461406.5),
        (2396839.5, 2396929.5),
        (2506370.5, 2506460.5),
    ];
    for (start, stop) in spans {
        for jd in crossings(&mut |jd| elong(jd), start, stop, 0.5)? {
            writeln!(out, "event\tnew\t{jd:.9}").unwrap();
        }
        for jd in crossings(&mut |jd| Ok(wrap(elong(jd)? - 180.0)), start, stop, 0.5)? {
            writeln!(out, "event\tfull\t{jd:.9}").unwrap();
        }
    }
    for k in 0..12 {
        let f = &mut |jd: f64| -> Result<f64> { Ok(wrap(lon(jd, MOON)? - 30.0 * f64::from(k))) };
        for jd in crossings(f, 2461314.5, 2461345.5, 0.25)? {
            writeln!(out, "event\tingress{k}\t{jd:.9}").unwrap();
        }
    }
    Ok(out)
}

/// `a` as an angle in -180..180 (Python's floored `%`; `a + 540` is never negative here).
fn wrap(a: f64) -> f64 {
    (a + 540.0).rem_euclid(360.0) - 180.0
}

/// The times in `start..stop` where `f` goes from negative to non-negative by an angle under
/// 180 degrees (not a wrap), found at `step` and bisected to under 1e-8 day.
fn crossings(
    f: &mut dyn FnMut(f64) -> Result<f64>,
    start: f64,
    stop: f64,
    step: f64,
) -> Result<Vec<f64>> {
    let mut out = Vec::new();
    let mut t = start;
    let mut prev = f(start)?;
    while t < stop {
        let u = t + step;
        let cur = f(u)?;
        if prev < 0.0 && 0.0 <= cur && cur - prev < 180.0 {
            let (mut lo, mut hi) = (t, u);
            while hi - lo > 1e-8 {
                let mid = (lo + hi) / 2.0;
                if f(mid)? < 0.0 {
                    lo = mid;
                } else {
                    hi = mid;
                }
            }
            out.push((lo + hi) / 2.0);
        }
        t = u;
        prev = cur;
    }
    Ok(out)
}

fn houses(jds: &[f64]) -> Result<String> {
    let systems = *b"PKEW";
    let mut lats: Vec<f64> = (-66..67).step_by(6).map(f64::from).collect();
    lats.extend([-65.9, -50.5, 50.5, 65.9]);
    let epsilons = [23.4392911, 23.0, 24.0];
    let sids = [
        ("FaganBradley", SIDM_FAGAN_BRADLEY),
        ("Lahiri", SIDM_LAHIRI),
    ];
    let mut out = String::new();
    write!(
        out,
        "# Swiss Ephemeris {} house cusps and ayanamsas. Made by `cargo xtask fixtures houses`;\n\
         # don't edit.\n\
         # house\tsystem\tarmc\tlat\teps\tcusp1..cusp12 (degrees)\n\
         # ayanamsa\tname\tjd_tt\twith nutation\twithout nutation (degrees)\n\
         # sidereal\tname\tbody\tjd_tt\tsidereal longitude, JPL mode (degrees)\n",
        version()
    )
    .unwrap();
    for eps in epsilons {
        for &lat in &lats {
            for armc in (0..360).step_by(15) {
                for hsys in systems {
                    let mut cusps = [0.0; 37];
                    let mut ascmc = [0.0; 10];
                    // SAFETY: the arrays have the 37 and 10 doubles the library may write.
                    let ret = unsafe {
                        swe_houses_armc(
                            f64::from(armc),
                            lat,
                            eps,
                            c_int::from(hsys),
                            cusps.as_mut_ptr(),
                            ascmc.as_mut_ptr(),
                        )
                    };
                    if ret < 0 {
                        // Placidus and Koch are undefined at or beyond the polar limit; no row.
                        if matches!(hsys, b'P' | b'K') && lat.abs() >= 90.0 - eps {
                            continue;
                        }
                        return Err(format!(
                            "houses_armc: error ({} armc {armc} lat {lat} eps {eps})",
                            char::from(hsys)
                        ));
                    }
                    write!(
                        out,
                        "house\t{}\t{armc}\t{lat:.1}\t{eps:.7}",
                        char::from(hsys)
                    )
                    .unwrap();
                    for c in &cusps[1..=12] {
                        write!(out, "\t{c:.9}").unwrap();
                    }
                    out.push('\n');
                }
            }
        }
    }
    for (name, mode) in sids {
        // SAFETY: plain numbers in.
        unsafe { swe_set_sid_mode(mode, 0.0, 0.0) };
        for &jd in jds.iter().step_by(2) {
            let with_nut = ayanamsa(jd, 0)?;
            let without = ayanamsa(jd, FLG_NONUT)?;
            writeln!(
                out,
                "ayanamsa\t{name}\t{jd:.9}\t{with_nut:.9}\t{without:.9}"
            )
            .unwrap();
        }
        for (body_name, body) in [("Sun", SUN), ("Moon", MOON)] {
            for &jd in jds.iter().take(12) {
                let (pos, ret) = calc(jd, body, FLG_JPLEPH | FLG_SIDEREAL)?;
                if (ret & FLG_JPLEPH) != FLG_JPLEPH {
                    return Err(format!("{body_name} at {jd}: fell back from JPL"));
                }
                writeln!(
                    out,
                    "sidereal\t{name}\t{body_name}\t{jd:.9}\t{:.10}",
                    pos[0]
                )
                .unwrap();
            }
        }
    }
    Ok(out)
}

fn declinations(jds: &[f64]) -> Result<String> {
    let mut out = String::new();
    write!(
        out,
        "# Swiss Ephemeris {} apparent geocentric declinations at TT instants, JPL (DE440) mode:\n\
         # declination (degrees) and its speed (degrees/day). Made by\n\
         # `cargo xtask fixtures declinations`; don't edit.\n\
         # body\tjd_tt\tdeclination\tspeed\n",
        version()
    )
    .unwrap();
    let flags = FLG_JPLEPH | FLG_EQUATORIAL | FLG_SPEED;
    for (name, body) in BODIES {
        for &jd in jds.iter().step_by(2) {
            let ([_, dec, _, _, dec_speed, _], ret) = calc(jd, body, flags)?;
            if (ret & FLG_JPLEPH) != FLG_JPLEPH && !is_node_or_apogee(body) {
                return Err(format!(
                    "{name} at {jd}: fell back from JPL (flags {ret:#x})"
                ));
            }
            writeln!(out, "{name}\t{jd:.9}\t{dec:.10}\t{dec_speed:.10}").unwrap();
        }
    }
    Ok(out)
}

/// A fresh, writable, NUL-terminated copy of a star's name. The library writes into it, so each
/// call gets its own.
fn star_buffer(star: &str) -> Result<[c_char; STAR_BUF]> {
    let name = c_path(star)?;
    let bytes = name.as_bytes();
    if bytes.len() >= 256 {
        return Err(format!("{star:?}: star name too long"));
    }
    let mut buf = [0; STAR_BUF];
    for (to, &from) in buf.iter_mut().zip(bytes) {
        *to = from as c_char;
    }
    Ok(buf)
}

/// `swe_fixstar2`: the six values and the returned flags.
fn fixstar2(star: &str, jd: f64, flags: i32) -> Result<([f64; 6], i32)> {
    let mut name = star_buffer(star)?;
    let mut xx = [0.0; 6];
    let mut serr: [c_char; 256] = [0; 256];
    // SAFETY: `name` has room for the expanded name, `xx` for the six doubles and `serr` is
    // the 256 bytes the function may write.
    let ret = unsafe {
        swe_fixstar2(
            name.as_mut_ptr(),
            jd,
            flags,
            xx.as_mut_ptr(),
            serr.as_mut_ptr(),
        )
    };
    if ret < 0 {
        return Err(format!("fixstar2 {star} at {jd}: {}", serr_text(&serr)));
    }
    Ok((xx, ret))
}

/// `swe_rise_trans` for a star, without refraction: the Julian date (UT) of the event.
fn rise_trans(start: f64, star: &str, rsmi: i32, mut geopos: [f64; 3]) -> Result<f64> {
    let mut name = star_buffer(star)?;
    let mut tret = [0.0; 10];
    let mut serr: [c_char; 256] = [0; 256];
    // SAFETY: `name` and `serr` are as for `swe_fixstar2`; `geopos` holds the three doubles
    // read and `tret` the ten that may be written. With a star name the body number is unused.
    let ret = unsafe {
        swe_rise_trans(
            start,
            SUN,
            name.as_mut_ptr(),
            FLG_JPLEPH,
            rsmi,
            geopos.as_mut_ptr(),
            0.0,
            0.0,
            tret.as_mut_ptr(),
            serr.as_mut_ptr(),
        )
    };
    if ret != 0 {
        return Err(format!("result {ret}: {}", serr_text(&serr)));
    }
    Ok(tret[0])
}

/// `swe_heliacal_ut`, the heliacal rising after `start`: its start of visibility, optimum and
/// end. The library fills in defaults in the arrays it is given, so they are copies.
fn heliacal_rising(start: f64, star: &str, mut geopos: [f64; 3], flags: i32) -> Result<[f64; 3]> {
    let mut name = star_buffer(star)?;
    let mut atmosphere = catalogue::ATMOSPHERE;
    let mut observer = catalogue::OBSERVER;
    let mut dret = [0.0; 50];
    let mut serr: [c_char; 256] = [0; 256];
    // SAFETY: `geopos`, `atmosphere` and `observer` have the 3, 4 and 6 doubles the function
    // uses, `dret` the 50 it may write, and `name` and `serr` are as for `swe_fixstar2`.
    let ret = unsafe {
        swe_heliacal_ut(
            start,
            geopos.as_mut_ptr(),
            atmosphere.as_mut_ptr(),
            observer.as_mut_ptr(),
            name.as_mut_ptr(),
            HELIACAL_RISING,
            flags,
            dret.as_mut_ptr(),
            serr.as_mut_ptr(),
        )
    };
    if ret < 0 {
        return Err(format!(
            "heliacal_ut {star} at {start}: {}",
            serr_text(&serr)
        ));
    }
    Ok([dret[0], dret[1], dret[2]])
}

/// The ephemeris used at `jd`: before this date the Swiss Ephemeris' own files (DE440 starts
/// in 1550).
fn mode_of(jd: f64) -> (&'static str, i32) {
    if jd < 2000000.0 {
        ("swiss", FLG_SWIEPH)
    } else {
        ("jpl", FLG_JPLEPH)
    }
}

/// Sirius from the crate's own catalogue (the file at `path`), given to the library as a
/// fixed-star file in its data directory `ephe`.
fn stars(jds: &[f64], ephe: &str, path: &str) -> Result<String> {
    let text = std::fs::read_to_string(path).map_err(|e| format!("{path}: {e}"))?;
    let (file, star) = catalogue::sefstars(&text)?;
    let sefstars = Path::new(ephe).join("sefstars.txt");
    std::fs::write(&sefstars, file).map_err(|e| format!("{}: {e}", sefstars.display()))?;
    let mut out = catalogue::header(&version(), &star);

    for &jd in jds {
        let (mode, flag) = mode_of(jd);
        let (eq, ret) = fixstar2(&star, jd, flag | FLG_EQUATORIAL)?;
        let (ec, ret2) = fixstar2(&star, jd, flag)?;
        if (ret & flag) != flag || (ret2 & flag) != flag {
            return Err(format!(
                "{star} at {jd}: fell back from {mode} (flags {ret:#x} {ret2:#x})"
            ));
        }
        writeln!(
            out,
            "apparent\t{mode}\t{jd:.9}\t{:.10}\t{:.10}\t{:.10}\t{:.10}",
            eq[0], eq[1], ec[0], ec[1]
        )
        .unwrap();
    }
    for &jd in jds {
        let (mode, flag) = mode_of(jd);
        let (xx, ret) = fixstar2(&star, jd, flag | FLG_EQUATORIAL | FLG_J2000 | FLG_ICRS)?;
        if (ret & flag) != flag {
            return Err(format!(
                "{star} at {jd}: fell back from {mode} (flags {ret:#x})"
            ));
        }
        writeln!(out, "icrs\t{mode}\t{jd:.9}\t{:.10}\t{:.10}", xx[0], xx[1]).unwrap();
    }

    // Rising and setting, about twenty dates in 1800-2200 at each site.
    for (name, lon, lat, alt) in SITES {
        for k in 0..20 {
            let start = 2378596.5 + 7200.0 * f64::from(k);
            for (kind, event) in [("rise", CALC_RISE), ("set", CALC_SET)] {
                let rsmi = event | BIT_NO_REFRACTION | BIT_DISC_CENTER;
                let jd = rise_trans(start, &star, rsmi, [lon, lat, alt])
                    .map_err(|e| format!("{kind} {name} at {start}: {e}"))?;
                writeln!(out, "{kind}\t{name}\t{start:.9}\t{jd:.9}").unwrap();
            }
        }
    }

    // Heliacal risings, every 10 years over 1800-2200, and five years near 1300 BCE.
    for (name, lon, lat, alt) in SITES {
        for year in (1800..=2200).step_by(10).chain(-1301..-1296) {
            let calendar = if year >= 1583 { GREG_CAL } else { JUL_CAL };
            let start = julday(year, 1, 1, 0.0, calendar);
            let (mode, flag) = mode_of(start);
            let [first, best, last] =
                heliacal_rising(start, &star, [lon, lat, alt], flag | HELFLAG_VISLIM_NOMOON)?;
            writeln!(
                out,
                "heliacal\t{name}\t{mode}\t{year}\t{start:.9}\t{first:.9}\t{best:.9}\t{last:.9}"
            )
            .unwrap();
        }
    }
    Ok(out)
}

fn run(args: &[String]) -> Result {
    let usage = || {
        "usage: swiss-driver positions|houses|declinations|stars JPL EPHE INSTANTS OUT [CATALOGUE]"
            .to_string()
    };
    let [mode, jpl, ephe, instants, out, rest @ ..] = args else {
        return Err(usage());
    };
    type Make<'a> = Box<dyn Fn(&[f64]) -> Result<String> + 'a>;
    let make: Make = match (mode.as_str(), rest) {
        ("positions", []) => Box::new(positions),
        ("houses", []) => Box::new(houses),
        ("declinations", []) => Box::new(declinations),
        ("stars", [catalogue]) => Box::new(move |jds: &[f64]| stars(jds, ephe, catalogue)),
        _ => return Err(usage()),
    };
    setup(jpl, ephe)?;
    let text = make(&read_instants(instants)?)?;
    std::fs::write(out, text).map_err(|e| format!("{out}: {e}"))
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if let Err(e) = run(&args) {
        eprintln!("swiss-driver: {e}");
        std::process::exit(1);
    }
}
