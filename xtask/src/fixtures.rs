//! Reference data for the crate: fetched once from the sources and
//! checked in, so tests run offline and the numbers can't drift.
//!
//! The crate's data:
//!
//! - `data/horizons-tdb-ut1.tsv`: JPL Horizons' TDB − UT1 (its observer
//!   quantity 30), monthly from 1800 to its switch from UT1 to UTC on 1962-01-19 12:00.
//! - `data/iers-ut1-utc.tsv`: IERS's UT1 − UTC (EOP 20 C04), monthly from
//!   1962.
//! - `data/usno-tt-ut1.tsv`: USNO's monthly TT − UT1, after the IERS series
//!   ends.
//! - `data/iers-bulletin-a.tsv`: the IERS's Bulletin A UT1 − UTC, daily after USNO's series:
//!   its rapid values, then its predictions a year ahead.
//! - `data/leap-seconds.list`: the IANA leap second list.
//! - `data/iers-tab5.3a.txt` and `iers-tab5.3b.txt`: the IAU 2000A_R06
//!   nutation series, from the IERS Conventions (2010), chapter 5.
//! - `data/vsop87/VSOP87E.*`: VSOP87E (Bretagnon and Francou, 1988), the
//!   barycentric rectangular series of the Sun and planets, from IMCCE.
//! - `data/elpmpp02/ELP_*.S*`: ELP/MPP02 (Chapront and Francou, 2003), the
//!   authors' series files as distributed by the Paris Observatory, from a mirror (their FTP
//!   server doesn't answer over HTTP), pinned to a commit.
//!
//! Test data:
//!
//! - `tests/data/horizons/tdb-ut.tsv`: Horizons' TDB − UT, monthly from 1800
//!   to 2200: UT1 before the switch, UTC after.
//! - `tests/data/horizons/positions.tsv`: Horizons' apparent positions of
//!   the Sun, Moon and planets at fixed TT instants across 1800–2200.
//! - `tests/data/swisseph/positions.tsv`: the Swiss Ephemeris' positions at
//!   the same instants, in its JPL (DE440) and own modes, and its ΔT. Made by a driver built
//!   in `target/` from the Swiss Ephemeris' C source (this and the other files in
//!   `tests/data/swisseph/`): the Swiss Ephemeris is AGPL-3.0, so only its numbers come here,
//!   never its code.
//! - `tests/data/swisseph/houses.tsv`: its house cusps (Placidus, Koch, Equal, Whole Sign)
//!   on a grid of sidereal time, latitude and obliquity, its Fagan-Bradley and Lahiri
//!   ayanamsas, and a few sidereal Sun and Moon longitudes.
//! - `tests/data/swisseph/declinations.tsv`: its apparent declinations and their speeds
//!   (JPL mode), for the planets, the mean and true nodes and the mean apogee.
//! - `tests/data/swisseph/stars.tsv`: its apparent positions of Sirius, fed the crate's own
//!   `data/stars.tsv` row through a fixed-star file, at some 200 instants in 1800–2200 and five
//!   near 1300 BCE; its risings and settings of Sirius at Luxor and Heliopolis; and its
//!   heliacal risings (`swe_heliacal_ut`) there. The part is `stars`.

use std::fmt::Write as _;
use std::fs;
use std::process::Command;

use crate::check_usno::{C04_FILE, DELTAT_FILE, FINALS_FILE, KEPT_DIR, source_line};
use crate::{Result, root};

const HORIZONS: &str = "https://ssd.jpl.nasa.gov/api/horizons.api";

/// The bodies, by Horizons ID.
const BODIES: [(&str, &str); 13] = [
    ("Sun", "10"),
    ("Moon", "301"),
    ("Mercury", "199"),
    ("Venus", "299"),
    ("Mars", "499"),
    ("Jupiter", "599"),
    ("Saturn", "699"),
    // The planets' system barycentres, which DE440 gives (and the Swiss Ephemeris uses).
    ("MarsBarycenter", "4"),
    ("JupiterBarycenter", "5"),
    ("SaturnBarycenter", "6"),
    // The outer planets, as DE440's barycentres (7, 8, 9), which the `outer-planets` feature has.
    ("UranusBarycenter", "7"),
    ("NeptuneBarycenter", "8"),
    ("PlutoBarycenter", "9"),
];

/// The fixtures, by name.
/// A fixture: what makes it.
type Part = fn() -> Result;

const PARTS: [(&str, Part); 13] = [
    ("deltat", deltat),
    ("usno", usno),
    ("leap-seconds", leap_seconds),
    ("nutation", nutation),
    ("theories", theories),
    ("positions", positions),
    ("sidereal", sidereal),
    ("rise-set", rise_set),
    ("swisseph", swisseph),
    ("houses", houses),
    ("declinations", declinations),
    ("stars", stars),
    ("de440", crate::de440::pipeline),
];

/// `cargo xtask fixtures [PART...]`: fetches the named fixtures, or every one.
pub fn run(names: &[&str]) -> Result {
    for name in names {
        if !PARTS.iter().any(|(n, _)| n == name) {
            let all: Vec<&str> = PARTS.iter().map(|(n, _)| *n).collect();
            return Err(format!("no fixture {name:?}; there are {}", all.join(", ")));
        }
    }
    for (name, part) in PARTS {
        if names.is_empty() || names.contains(&name) {
            part()?;
        }
    }
    Ok(())
}

/// The Julian date of Horizons' switch from UT1 to UTC: 1962-01-19 12:00.
const UTC_FROM: f64 = 2437684.0;

/// The Julian date at 0h of a Gregorian calendar date.
fn jd(y: i32, m: i32, d: i32) -> f64 {
    let (y, m) = if m <= 2 { (y - 1, m + 12) } else { (y, m) };
    let a = y.div_euclid(100);
    let b = 2 - a + a.div_euclid(4);
    (365.25 * f64::from(y + 4716)).floor() + (30.6001 * f64::from(m + 1)).floor() + f64::from(d + b)
        - 1524.5
}

/// The Swiss Ephemeris fixtures, by the driver in `xtask/swiss` (built against the Swiss
/// Ephemeris' C source under `target/`), with DE440 and the Swiss Ephemeris' own files
/// downloaded there too.
fn swisseph() -> Result {
    swiss_run(
        "positions",
        "tests/data/swisseph/positions.tsv",
        &instants(),
        &[],
        &[],
    )
}

/// The Swiss Ephemeris' house cusps and ayanamsas, by the same driver.
fn houses() -> Result {
    swiss_run(
        "houses",
        "tests/data/swisseph/houses.tsv",
        &instants(),
        &[],
        &[],
    )
}

/// The Swiss Ephemeris' declinations, by the same driver.
fn declinations() -> Result {
    swiss_run(
        "declinations",
        "tests/data/swisseph/declinations.tsv",
        &instants(),
        &[],
        &[],
    )
}

/// The Swiss Ephemeris' fixed star Sirius, from the crate's own `data/stars.tsv` through a
/// fixed-star file of its own, by the same driver. Its
/// own files for 1300 BCE (DE440 starts in 1550) come with it.
fn stars() -> Result {
    swiss_run(
        "stars",
        "tests/data/swisseph/stars.tsv",
        &star_instants(),
        &["seplm18.se1", "semom18.se1"],
        &["data/stars.tsv"],
    )
}

/// About 200 instants over 1800–2200, and 5 in the year 1300 BCE (JD 1246598.5 is 1 January,
/// Julian calendar), as TT Julian dates to the second.
fn star_instants() -> Vec<f64> {
    const START: f64 = 2378496.5; // 1800-01-01
    const SPAN: f64 = 146097.0; // 400 years
    let mut x: u64 = 0x2545F4914F6CDD1D;
    let mut out = Vec::new();
    for _ in 0..200 {
        // splitmix64
        x = x.wrapping_add(0x9E3779B97F4A7C15);
        let mut z = x;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58476D1CE4E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D049BB133111EB);
        z ^= z >> 31;
        let u = (z >> 11) as f64 / (1u64 << 53) as f64;
        out.push(START + (u * SPAN * 86400.0).round() / 86400.0);
    }
    out.extend([0.0, 70.0, 140.0, 210.0, 280.0].map(|d| 1246598.5 + d));
    out
}

/// Runs a mode of the Rust driver in `xtask/swiss`, writing `out`. It gets the TT Julian dates
/// `instants`, in a file, and the repository files `args` (paths from the root) after the
/// output file; `files` are further Swiss Ephemeris data files to download. Everything it
/// downloaded or built under `target/swisseph` is deleted afterwards, whatever happened.
fn swiss_run(mode: &str, out: &str, instants: &[f64], files: &[&str], args: &[&str]) -> Result {
    let work = root().join("target/swisseph");
    let result = swiss_work(&work, mode, out, instants, files, args);
    let _ = fs::remove_dir_all(&work);
    result
}

fn swiss_work(
    work: &std::path::Path,
    mode: &str,
    out: &str,
    instants: &[f64],
    files: &[&str],
    args: &[&str],
) -> Result {
    let ephe = work.join("ephe");
    fs::create_dir_all(&ephe).map_err(|e| e.to_string())?;
    let download = |url: &str, to: &std::path::Path| -> Result {
        if to.exists() {
            return Ok(());
        }
        eprintln!("fixtures: downloading {url}");
        let status = Command::new("/usr/bin/curl")
            .args([
                "-sS",
                "--fail",
                "-L",
                "--proto",
                "=https",
                "--proto-redir",
                "=https",
            ])
            .args(["--max-filesize", DOWNLOAD_MAX_BYTES])
            .args([
                "--connect-timeout",
                "30",
                "--speed-limit",
                "1024",
                "--speed-time",
                "60",
            ])
            .arg("-o")
            .arg(to)
            .arg(url)
            .status()
            .map_err(|e| format!("curl: {e}"))?;
        if status.success() {
            Ok(())
        } else {
            Err(format!("{url}: {status}"))
        }
    };
    // The Swiss Ephemeris looks for the JPL file by name in its data directory.
    let jpl = ephe.join("de440.eph");
    checked_download(&jpl, JPL_URL, JPL_SHA256, &download)?;
    for f in ["sepl_18.se1", "semo_18.se1", "seas_18.se1"]
        .into_iter()
        .chain(files.iter().copied())
    {
        swiss_file(&ephe, f, &download)?;
    }
    let instants_file = work.join("instants.txt");
    let list: Vec<String> = instants.iter().map(|jd| format!("{jd:.9}")).collect();
    fs::write(&instants_file, list.join("\n") + "\n").map_err(|e| e.to_string())?;
    let out = root().join(out);
    fs::create_dir_all(out.parent().unwrap()).map_err(|e| e.to_string())?;
    let src = swiss_source(work, &download)?;
    let extra: Vec<std::path::PathBuf> = args.iter().map(|a| root().join(a)).collect();
    let mut paths: Vec<&std::path::Path> = vec![&jpl, &ephe, &instants_file, &out];
    paths.extend(extra.iter().map(std::path::PathBuf::as_path));
    run_command(&mut driver_command(mode, work, &src, &paths))?;
    println!("wrote {}", out.strip_prefix(root()).unwrap().display());
    Ok(())
}

/// The commit of aloistr/swisseph whose C source the driver is built from: the tag `v2.10.03`
/// (library version 2.10.03, `SE_VERSION` in `sweph.h`). It is the source pyswisseph 2.10.3.2
/// (the Python package the fixtures used before) bundles: that release's `libswe` submodule is
/// commit 696bda43 of astrorigin/swisseph, a fork, and every C file of the library (all of
/// `sweph.c`, `swephlib.c`, `swemmoon.c`, `swejpl.c`, `swehouse.c`, ... and their headers) has
/// the same git blob here; only the Windows DLL header differs. Checked 2026-12-15 by comparing
/// the two commits' trees through the GitHub API.
const SWISS_SRC_COMMIT: &str = "175e1fcb3108bcd5c0d146c803f51dcf23508012";

/// SHA-256 of `https://codeload.github.com/aloistr/swisseph/tar.gz/<SWISS_SRC_COMMIT>`
/// (8,288,483 bytes). Measured 2026-12-15 with `/usr/bin/shasum -a 256` on the first download,
/// made with the same curl options as every other download here and not unpacked until the hash
/// was recorded. GitHub generates the archive from the commit, so if it ever serves other bytes
/// the check fails; then compare the unpacked files with the commit's blobs before re-pinning.
const SWISS_SRC_SHA256: &str = "3fc81e72be98d4de80e9bf56fa6c6d1368327ee23f99db7415341f3b60e5f466";

/// The directory the archive unpacks to.
fn swiss_src_top() -> String {
    format!("swisseph-{SWISS_SRC_COMMIT}")
}

/// Downloads the pinned Swiss Ephemeris source archive into `work`, checks its SHA-256 before
/// anything is unpacked (a file that doesn't match is deleted and is an error) and unpacks it
/// under `work/src` only. Returns the source directory.
fn swiss_source(
    work: &std::path::Path,
    download: &dyn Fn(&str, &std::path::Path) -> Result,
) -> Result<std::path::PathBuf> {
    let archive = work.join("swisseph-src.tar.gz");
    let url = format!("https://codeload.github.com/aloistr/swisseph/tar.gz/{SWISS_SRC_COMMIT}");
    checked_download(&archive, &url, SWISS_SRC_SHA256, download)?;
    let top = swiss_src_top();
    check_archive(&archive, &top)?;
    let dest = work.join("src");
    fs::create_dir_all(&dest).map_err(|e| e.to_string())?;
    run_command(
        Command::new("/usr/bin/tar")
            .args(["-xzf"])
            .arg(&archive)
            .arg("-C")
            .arg(&dest)
            .arg("--no-same-owner"),
    )?;
    Ok(dest.join(top))
}

/// Lists `archive`, names alone and in full, and refuses it, before anything is unpacked, if
/// `check_archive_entries` does.
fn check_archive(archive: &std::path::Path, top: &str) -> Result {
    let list = |flag: &str| -> Result<String> {
        let out = Command::new("/usr/bin/tar")
            // tar then escapes what it can't print, and `check_archive_entries` refuses that.
            .env("LC_ALL", "C")
            .arg(flag)
            .arg(archive)
            .output()
            .map_err(|e| format!("tar: {e}"))?;
        if !out.status.success() {
            return Err(format!("tar {flag} {}: {}", archive.display(), out.status));
        }
        String::from_utf8(out.stdout).map_err(|e| format!("tar {flag}: {e}"))
    };
    check_archive_entries(&list("-tzf")?, &list("-tvzf")?, top)
}

/// Refuses an archive by its two listings, one entry per line: `names` (`tar -t`) and `long`
/// (`tar -tv`), in the same order. Each entry must lie in the top directory `top` with no `..`,
/// and be a file, a folder or a symlink whose target is relative and has no `..`. A listing
/// that could be read two ways is refused.
fn check_archive_entries(names: &str, long: &str, top: &str) -> Result {
    use std::path::Component;
    let names: Vec<&str> = names.split_terminator('\n').collect();
    let long: Vec<&str> = long.split_terminator('\n').collect();
    if names.len() != long.len() {
        return Err("the Swiss Ephemeris archive's two listings differ in length".to_string());
    }
    for (entry, line) in names.into_iter().zip(long) {
        let refuse = |why: &str| {
            Err(format!(
                "the Swiss Ephemeris archive has an entry {entry:?} {why}"
            ))
        };
        // A backslash is how tar writes a newline or another control character.
        if line.chars().any(|c| c == '\\' || c.is_control()) {
            return refuse("with a character that can't be read with certainty");
        }
        let mut parts = std::path::Path::new(entry).components();
        if parts.next() != Some(Component::Normal(top.as_ref()))
            || !parts.all(|c| matches!(c, Component::Normal(_)))
        {
            return refuse(&format!("outside {top}/ or with .. in it"));
        }
        match line.chars().next() {
            Some('-' | 'd') => {}
            Some('l') => {
                // Exactly one arrow, right after the name, so the target is what follows it.
                let mut halves = line.split(" -> ");
                let (Some(before), Some(target), None) =
                    (halves.next(), halves.next(), halves.next())
                else {
                    return refuse("that is a link whose target can't be told from its name");
                };
                if !before.ends_with(entry)
                    || target.is_empty()
                    || target.starts_with('/')
                    || target.split('/').any(|part| part == "..")
                {
                    return refuse(&format!("that links to {target:?}"));
                }
            }
            _ => return refuse("that is not a file, a folder or a symlink"),
        }
    }
    Ok(())
}

/// `cargo run` of the driver in `xtask/swiss` for `mode`, with `args` after it (the JPL file,
/// the data directory, the instants file, the output file, then any repository files). It
/// builds in `work/build` against the source in `src`, and nowhere else.
fn driver_command(
    mode: &str,
    work: &std::path::Path,
    src: &std::path::Path,
    args: &[&std::path::Path],
) -> Command {
    let cargo = std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into());
    let mut cmd = Command::new(cargo);
    cmd.args(["run", "--release", "--locked", "--manifest-path"])
        .arg(root().join("xtask/swiss/Cargo.toml"))
        .arg("--")
        .arg(mode)
        .args(args)
        .env("CARGO_TARGET_DIR", work.join("build"))
        .env("SWISS_SRC", src);
    cmd
}

/// The commit of aloistr/swisseph the data files come from, `sepl_18.se1` excepted (below). A
/// commit, not `master`, so the hashes below stay true. Measured 2026-12-13: the files are the
/// same at `master` then.
const SWISS_COMMIT: &str = "e28c26536716e03c4530c93d08996e8d1fbb6a23";

/// The commit `sepl_18.se1` (the planets, 1800-2400) is taken from, an older one than
/// `SWISS_COMMIT`. Upstream replaced that file on 2026-11-21 (commit bab4682, a recompressed
/// ephemeris whose numbers differ in the last digits). The first reference fixtures were made
/// on 2026-11-09 with the file as it was at this commit (blob 786702c, 484,061 bytes), and
/// those of 2026-12-22 with it too. Pin set 2026-12-22.
const SWISS_SEPL_COMMIT: &str = "cae9ecd4b201544d85e411aced17660932514d43";

/// SHA-256 of each Swiss Ephemeris data file at `SWISS_COMMIT` (`sepl_18.se1`: at
/// `SWISS_SEPL_COMMIT`), measured 2026-12-13 (`sepl_18.se1`: 2026-12-22) with `shasum -a 256`
/// on a fresh download. A file not listed here is refused.
const SWISS_SHA256: [(&str, &str); 5] = [
    (
        "sepl_18.se1",
        "ca1393ceab3a44fbc895887cf789c68819ae6a1cbc9b22225872dbe4ccd99a66",
    ),
    (
        "semo_18.se1",
        "1ca07bd67c24374d77226180c20a4f9996cba013697894810518e7eb582ca4f7",
    ),
    (
        "seas_18.se1",
        "911a60ed2d706049dab426c03ebc58978fbef20ffd22f9ad957daa2a721e7d89",
    ),
    (
        "seplm18.se1",
        "492152385205e26ffbb3ff2a6f9f466ec817f162a4c9a1fa373a5d7b417a5e40",
    ),
    (
        "semom18.se1",
        "e3920cb18cbf756737c8429af100f6ca90a498761c65e3b87262e879c22f0566",
    ),
];

/// Fetches the Swiss Ephemeris file `f` into `ephe` (by `download`, which leaves a file already
/// there) and checks its SHA-256 against `SWISS_SHA256`, a file already on disk too. A file
/// that doesn't match is deleted and is an error.
fn swiss_file(
    ephe: &std::path::Path,
    f: &str,
    download: &dyn Fn(&str, &std::path::Path) -> Result,
) -> Result {
    let expected = SWISS_SHA256
        .iter()
        .find(|(name, _)| *name == f)
        .map(|(_, hash)| *hash)
        .ok_or_else(|| format!("{f}: no SHA-256 is pinned for this Swiss Ephemeris file"))?;
    let commit = if f == "sepl_18.se1" {
        SWISS_SEPL_COMMIT
    } else {
        SWISS_COMMIT
    };
    let url = format!("https://raw.githubusercontent.com/aloistr/swisseph/{commit}/ephe/{f}");
    checked_download(&ephe.join(f), &url, expected, download)
}

/// JPL's DE440 for the Swiss Ephemeris (Linux, 1550-2650), and its SHA-256. Measured
/// 2026-12-13: 102,272,352 bytes. If JPL changes the file, update both.
const JPL_URL: &str = "https://ssd.jpl.nasa.gov/ftp/eph/planets/Linux/de440/linux_p1550p2650.440";
const JPL_SHA256: &str = "29915576d0a6555766b99485ac3056ee415e86df4fce282611c31afb329ad062";

/// Fetches `url` to `to` by `download` (which leaves a file already there) and checks its
/// SHA-256 against `expected`, a file already on disk too. A file that doesn't match is deleted
/// and is an error naming both hashes.
fn checked_download(
    to: &std::path::Path,
    url: &str,
    expected: &str,
    download: &dyn Fn(&str, &std::path::Path) -> Result,
) -> Result {
    download(url, to)?;
    let actual = crate::de440::sha256(to)?;
    if actual != expected {
        let _ = fs::remove_file(to);
        let name = to.file_name().unwrap_or_default().to_string_lossy();
        return Err(format!("{name}: expected SHA-256 {expected}, got {actual}"));
    }
    Ok(())
}

fn run_command(cmd: &mut Command) -> Result {
    let status = cmd.status().map_err(|e| format!("{cmd:?}: {e}"))?;
    if status.success() {
        Ok(())
    } else {
        Err(format!("{cmd:?}: {status}"))
    }
}

/// The most `fetch` takes of one response (curl `--max-filesize`: curl 8.4.0 and later also
/// stops a transfer that passes the limit when the server sent no Content-Length; older curl
/// checks only a Content-Length the server sends). Measured 2026-12-13: the largest is IERS EOP
/// 20 C04 at 5.07 MB, then USNO finals2000A.all at 3.78 MB; about 4x that.
const FETCH_MAX_BYTES: &str = "20971520"; // 20 MiB

/// The most the Swiss Ephemeris work downloads per file (curl `--max-filesize`, enforced as for
/// `FETCH_MAX_BYTES`). Measured 2026-12-13: the largest is
/// JPL's linux_p1550p2650.440 at 102.3 MB (the Swiss Ephemeris files are under 1.4 MB); about
/// 4x that.
const DOWNLOAD_MAX_BYTES: &str = "419430400"; // 400 MiB

fn fetch(url: &str) -> Result<String> {
    let out = Command::new("/usr/bin/curl")
        .args(["-sS", "--fail", "-m", "120", "-L", "--proto", "=https"])
        .args(["--proto-redir", "=https", "--max-filesize", FETCH_MAX_BYTES])
        .arg(url)
        .output()
        .map_err(|e| format!("curl: {e}"))?;
    if !out.status.success() {
        return Err(format!("{url}: {}", String::from_utf8_lossy(&out.stderr)));
    }
    String::from_utf8(out.stdout).map_err(|e| format!("{url}: {e}"))
}

/// The Earth-orientation file Horizons used (its `EOP file` and `EOP coverage` header lines).
/// Rows past the data's end move with each Horizons rebuild, so a fixture records which file it
/// was fetched against; all the responses of one fixture must name the same one.
#[derive(Default)]
struct Eop(Option<(String, String)>);

impl Eop {
    fn note(&mut self, file: String, coverage: String) -> Result {
        match &self.0 {
            Some(seen) if *seen != (file.clone(), coverage.clone()) => Err(format!(
                "Horizons changed its EOP file mid-fetch ({} -> {file}); rerun",
                seen.0
            )),
            _ => {
                self.0 = Some((file, coverage));
                Ok(())
            }
        }
    }

    /// `text` with the two EOP lines added to its header, above the column names (its last
    /// comment line).
    fn stamp(&self, text: &str) -> Result<String> {
        let (file, coverage) = self.0.as_ref().ok_or("no Horizons response")?;
        let at = text
            .lines()
            .take_while(|l| l.starts_with('#'))
            .count()
            .checked_sub(1)
            .ok_or("no header")?;
        let mut out = String::new();
        for (i, l) in text.lines().enumerate() {
            if i == at {
                writeln!(
                    out,
                    "# Horizons EOP file: {file}\n# EOP coverage: {coverage}"
                )
                .unwrap();
            }
            writeln!(out, "{l}").unwrap();
        }
        Ok(out)
    }
}

/// A Horizons observer table for `body` from the geocentre, as CSV rows between `$$SOE` and
/// `$$EOE`.
fn horizons(body: &str, params: &[(&str, &str)], eop: &mut Eop) -> Result<Vec<Vec<String>>> {
    horizons_at(body, "500@399", params, eop)
}

/// A Horizons observer table for `body` from `center`.
fn horizons_at(
    body: &str,
    center: &str,
    params: &[(&str, &str)],
    eop: &mut Eop,
) -> Result<Vec<Vec<String>>> {
    let mut url = format!(
        "{HORIZONS}?format=text&COMMAND='{body}'&OBJ_DATA='NO'&MAKE_EPHEM='YES'&EPHEM_TYPE='OBSERVER'\
         &CENTER='{center}'&CSV_FORMAT='YES'&ANG_FORMAT='DEG'&EXTRA_PREC='YES'"
    );
    for (k, v) in params {
        write!(url, "&{k}='{v}'").unwrap();
    }
    let text = fetch(&url.replace(' ', "%20"))?;
    let (rows, file, coverage) = parse_horizons(&text)?;
    eop.note(file, coverage)?;
    Ok(rows)
}

/// The longest an `EOP file` or `EOP coverage` value may be; real ones are under 80 bytes.
const EOP_VALUE_MAX: usize = 200;

/// `value` if it can safely go in a committed fixture header: not empty, at most
/// `EOP_VALUE_MAX` bytes, printable ASCII only.
fn eop_value(key: &str, value: String) -> Result<String> {
    if value.is_empty() || value.len() > EOP_VALUE_MAX {
        return Err(format!(
            "Horizons: {key} is empty or longer than {EOP_VALUE_MAX} bytes ({} bytes)",
            value.len()
        ));
    }
    if !value.bytes().all(|b| (0x20..0x7f).contains(&b)) {
        return Err(format!(
            "Horizons: {key} has characters beyond printable ASCII"
        ));
    }
    Ok(value)
}

/// At most the first `max` bytes of `text`, cut on a character boundary.
fn excerpt(text: &str, max: usize) -> &str {
    let mut end = max.min(text.len());
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    &text[..end]
}

/// The rows of a Horizons response, and its `EOP file` and `EOP coverage` header values.
fn parse_horizons(text: &str) -> Result<(Vec<Vec<String>>, String, String)> {
    let start = text
        .find("$$SOE")
        .ok_or_else(|| format!("Horizons: no ephemeris:\n{:?}", excerpt(text, 2000)))?;
    let end = text[start..]
        .find("$$EOE")
        .map(|i| start + i)
        .ok_or("Horizons: unterminated ephemeris")?;
    let header = |key: &str| {
        text[..start]
            .lines()
            .find_map(|l| l.strip_prefix(key))
            .and_then(|l| l.split_once(':'))
            .map(|(_, v)| v.trim().to_string())
            .ok_or_else(|| format!("Horizons: no {key} line"))
    };
    let (file, coverage) = (
        eop_value("EOP file", header("EOP file")?)?,
        eop_value("EOP coverage", header("EOP coverage")?)?,
    );
    let rows = text
        .get(start + 5..end)
        .ok_or("Horizons: bad ephemeris bounds")?
        .lines()
        .filter(|l| !l.trim().is_empty())
        .map(|l| l.split(',').map(|f| f.trim().to_string()).collect())
        .collect();
    Ok((rows, file, coverage))
}

/// The Earth's rotation from 1962: IERS's UT1 − UTC (EOP 20 C04, daily at 0h UTC) on the
/// first of each month while it lasts, then USNO's monthly TT − UT1, which runs a little
/// later, then the IERS's Bulletin A, daily: its rapid values and its predictions, a year on.
fn usno() -> Result {
    let c04 =
        fetch("https://datacenter.iers.org/data/latestVersion/EOP_20_C04_one_file_1962-now.txt")?;
    let fetched = jiff::Timestamp::now()
        .to_zoned(jiff::tz::TimeZone::UTC)
        .date()
        .to_string();
    keep(C04_FILE, &c04)?;
    let c04_hash = sha256_text(&c04)?;
    let mut iers = String::from(
        "# IERS EOP 20 C04 UT1 - UTC, seconds, on the first of each month at 0h UTC. Fetched by\n\
         # `cargo xtask fixtures`; don't edit.\n",
    );
    iers.push_str(&source_line(C04_FILE, &c04_hash, &fetched));
    iers.push_str("# jd_utc\tUT1-UTC\n");
    let mut last = 0.0;
    for line in c04.lines().filter(|l| !l.starts_with('#')) {
        let f: Vec<&str> = line.split_whitespace().collect();
        if f.len() < 8 || f[2] != "1" {
            continue;
        }
        let (y, m): (i32, i32) = (
            f[0].parse().map_err(|_| "bad year")?,
            f[1].parse().map_err(|_| "bad month")?,
        );
        last = jd(y, m, 1);
        writeln!(iers, "{last:.1}\t{}", f[7]).unwrap();
    }
    write_file("data/iers-ut1-utc.tsv", &iers)?;

    let monthly = fetch("https://maia.usno.navy.mil/ser7/deltat.data")?;
    keep(DELTAT_FILE, &monthly)?;
    let monthly_hash = sha256_text(&monthly)?;
    let mut out = String::from(
        "# USNO's observed TT - UT1, seconds, monthly (deltat.data), after the IERS series ends.\n\
         # Fetched by `cargo xtask fixtures`; don't edit.\n",
    );
    out.push_str(&source_line(DELTAT_FILE, &monthly_hash, &fetched));
    out.push_str("# jd_ut1\tTT-UT1\n");
    for line in monthly.lines() {
        let f: Vec<&str> = line.split_whitespace().collect();
        if let [y, m, d, dt] = f[..] {
            let day = jd(
                y.parse().map_err(|_| "bad year")?,
                m.parse().map_err(|_| "bad month")?,
                d.parse().map_err(|_| "bad day")?,
            );
            if day > last {
                writeln!(out, "{day:.1}\t{dt}").unwrap();
                last = day;
            }
        }
    }
    write_file("data/usno-tt-ut1.tsv", &out)?;

    // finals2000A.all, fixed columns: the MJD in 8–15, then UT1 − UTC's flag (I, rapid; P,
    // predicted) in 58 and its value in 59–68.
    let finals = fetch("https://maia.usno.navy.mil/ser7/finals2000A.all")?;
    keep(FINALS_FILE, &finals)?;
    let finals_hash = sha256_text(&finals)?;
    let mut out = String::from(
        "# The IERS's Bulletin A UT1 - UTC, seconds, daily at 0h UTC (finals2000A.all, from USNO),\n\
         # after USNO's series: rapid values (I), then predictions (P). Fetched by\n\
         # `cargo xtask fixtures`; don't edit.\n",
    );
    out.push_str(&source_line(FINALS_FILE, &finals_hash, &fetched));
    out.push_str("# jd_utc\tUT1-UTC\tflag\n");
    let mut predicted = 0;
    for line in finals.lines() {
        let (Some(mjd), Some(flag), Some(dut)) =
            (line.get(7..15), line.get(57..58), line.get(58..68))
        else {
            continue;
        };
        let (Ok(mjd), Ok(dut)) = (mjd.trim().parse::<f64>(), dut.trim().parse::<f64>()) else {
            continue;
        };
        let day = mjd + 2400000.5;
        if day > last && matches!(flag, "I" | "P") {
            writeln!(out, "{day:.1}\t{dut}\t{flag}").unwrap();
            predicted += usize::from(flag == "P");
        }
    }
    if predicted < 300 {
        return Err(format!(
            "finals2000A.all: {predicted} days of predictions, not a year"
        ));
    }
    write_file("data/iers-bulletin-a.tsv", &out)
}

/// Horizons' TDB − UT (quantity 30) on the first of each month from 1800 to 2200: as a
/// fixture, and before its switch to UTC, as the crate's ΔT.
fn deltat() -> Result {
    let mut out = String::from(
        "# JPL Horizons' TDB - UT (observer quantity 30), seconds, on the first of each month at\n\
         # 0h UT: UT1 before 1962-01-19 12:00, UTC after. Fetched by `cargo xtask fixtures`;\n\
         # don't edit.\n# year\tmonth\tTDB-UT\n",
    );
    let mut eop = Eop::default();
    for year in (1800..2200).step_by(25) {
        let rows = horizons(
            "10",
            &[
                ("START_TIME", &format!("{year}-01-01")),
                ("STOP_TIME", &format!("{}-01-01", year + 25)),
                ("STEP_SIZE", "1 MONTHS"),
                ("QUANTITIES", "30"),
            ],
            &mut eop,
        )?;
        for r in rows {
            // "1800-Jan-01 00:00", "", "", "18.622435"
            let date = &r[0];
            let (y, rest) = date
                .split_once('-')
                .ok_or_else(|| format!("bad date {date}"))?;
            let mon = &rest[..3];
            let m = [
                "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
            ]
            .iter()
            .position(|x| *x == mon)
            .ok_or_else(|| format!("bad month {mon}"))?
                + 1;
            let dt = r.iter().rev().find(|f| !f.is_empty()).ok_or("no ΔT")?;
            writeln!(out, "{y}\t{m}\t{dt}").unwrap();
        }
    }
    // The last row of each 25-year request repeats as the first of the next.
    let mut seen = std::collections::HashSet::new();
    let rows: Vec<&str> = out
        .lines()
        .filter(|l| l.starts_with('#') || seen.insert(*l))
        .collect();
    write_file(
        "tests/data/horizons/tdb-ut.tsv",
        &eop.stamp(&(rows.join("\n") + "\n"))?,
    )?;

    let mut data = String::from(
        "# JPL Horizons' TDB - UT1 (observer quantity 30), seconds, on the first of each month at\n\
         # 0h UT1, to its switch from UT1 to UTC on 1962-01-19 12:00. Fetched by\n\
         # `cargo xtask fixtures`; don't edit.\n# jd_ut1\tTDB-UT1\n",
    );
    for row in rows.iter().filter(|l| !l.starts_with('#')) {
        let f: Vec<&str> = row.split('\t').collect();
        let year = f[0].parse().map_err(|_| "bad year")?;
        let day = jd(year, f[1].parse().map_err(|_| "bad month")?, 1);
        if day < UTC_FROM {
            writeln!(data, "{day:.1}\t{}", f[2]).unwrap();
        }
    }
    write_file("data/horizons-tdb-ut1.tsv", &eop.stamp(&data)?)
}

/// The mirror of the ELP/MPP02 distribution, and the commit the files are taken from.
const ELP_MIRROR: &str = "https://raw.githubusercontent.com/THRASTRO/ephem.js/2f679a1f698b4f20f9579d94da24af51559458ed/src/elpmpp02/data";

/// The analytical theories' series, as their authors distribute them.
fn theories() -> Result {
    for body in ["sun", "mer", "ven", "ear", "mar", "jup", "sat"] {
        let url = format!("https://ftp.imcce.fr/pub/ephem/planets/vsop87/VSOP87E.{body}");
        let name = format!("VSOP87E.{body}");
        let text = pinned_fetch(&name, &url, &retry)?;
        write_file(&format!("data/vsop87/{name}"), &text)?;
    }
    for f in [
        "ELP_MAIN.S1",
        "ELP_MAIN.S2",
        "ELP_MAIN.S3",
        "ELP_PERT.S1",
        "ELP_PERT.S2",
        "ELP_PERT.S3",
    ] {
        let text = pinned_fetch(f, &format!("{ELP_MIRROR}/{f}"), &retry)?;
        write_file(&format!("data/elpmpp02/{f}"), &text)?;
    }
    Ok(())
}

/// SHA-256 of the static inputs (files that never change upstream), as served on 2026-12-14
/// and measured with `shasum -a 256` on a fresh download; the committed copies in `data/` are
/// byte-identical to them. A mismatch means the source changed: look upstream before
/// re-pinning. A name not listed here is refused. Keyed by file name: the ELP/MPP02 files from
/// `ELP_MIRROR`, the VSOP87E files from IMCCE, the IERS Conventions' `tab5.3*` tables.
const STATIC_SHA256: [(&str, &str); 15] = [
    (
        "ELP_MAIN.S1",
        "3602147c43b77f86394c9034ea0e66807c6a674eeac87ada2a23aecd328706f1",
    ),
    (
        "ELP_MAIN.S2",
        "c06fca782f973a5365a4a19dd8b8a2a5ce711063e007ad929be6206686e459b8",
    ),
    (
        "ELP_MAIN.S3",
        "22f2cebde62d7451bc984ea67716b32091848c6f33ce746a9d1ba5de76074a56",
    ),
    (
        "ELP_PERT.S1",
        "222b2895f476370e93b05c50bc207d5f637ca3cd7002f848054ff44b9f1742ba",
    ),
    (
        "ELP_PERT.S2",
        "0fd9af9d5e79fb9315c2ea295c8abe8f1ca385401fa93c8a032d64eb45c7d209",
    ),
    (
        "ELP_PERT.S3",
        "15123e2eb0683ebffacc2b67339693532060a4db1f9c26eba502e0dad941d216",
    ),
    (
        "VSOP87E.sun",
        "ef9fe6239d8c2c9b451dfd8dfa5fbaf1427003cf0d58e995a3c36c4e590cfbbc",
    ),
    (
        "VSOP87E.mer",
        "edc57deaaaab9a44f08de65446ec059d10f8317d54c8985165068cd4e2f0c69e",
    ),
    (
        "VSOP87E.ven",
        "f50c1adb4bf1fe0bb3282cdccabaa1998e2b6e0f64e2aa347300db87ae3ede95",
    ),
    (
        "VSOP87E.ear",
        "d0781ee55a8215787c5d3dfc020a4c9f2ca61c1dbd8f7d67d5a96e6f7b47b5cb",
    ),
    (
        "VSOP87E.mar",
        "77977d409aa3a88c24321a47634dbd55a9afdc799a179977e7ab1919339da36e",
    ),
    (
        "VSOP87E.jup",
        "cad69c1c50a9e0e37192cd8de2cc03d91f29fd895b57650e226326d6bda0af65",
    ),
    (
        "VSOP87E.sat",
        "e32bee854f545af10f97291a4fe185fdd0ce1bd2727b92b1455f0cd5e610b70e",
    ),
    (
        "tab5.3a.txt",
        "6da73bfe10873ac815520d00fffd67114d647a34afebc5946cfc275e73693f32",
    ),
    (
        "tab5.3b.txt",
        "f0dff02c78809b629cc64e2a9fbeffaea5ae20f67e1a62a0ed966f8624807557",
    ),
];

/// SHA-256 of `text`'s bytes, by piping them to `shasum -a 256 -` (no file).
pub(crate) fn sha256_text(text: &str) -> Result<String> {
    use std::io::Write as _;
    use std::process::Stdio;
    let mut child = Command::new("/usr/bin/shasum")
        .args(["-a", "256", "-"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .map_err(|e| format!("shasum: {e}"))?;
    // shasum prints nothing until it has read all of stdin, so writing first can't block.
    let mut stdin = child.stdin.take().ok_or("shasum: no stdin")?;
    stdin
        .write_all(text.as_bytes())
        .map_err(|e| format!("shasum: {e}"))?;
    drop(stdin);
    let out = child
        .wait_with_output()
        .map_err(|e| format!("shasum: {e}"))?;
    if !out.status.success() {
        return Err(format!("shasum: {}", out.status));
    }
    let hash = String::from_utf8_lossy(&out.stdout);
    Ok(hash.split_whitespace().next().unwrap_or("").to_string())
}

/// The static input `name` at `url`, by `get`, checked against `STATIC_SHA256`. A name that
/// isn't pinned is refused before fetching; text that doesn't match is an error naming the URL
/// and both hashes.
fn pinned_fetch(name: &str, url: &str, get: &dyn Fn(&str) -> Result<String>) -> Result<String> {
    let expected = STATIC_SHA256
        .iter()
        .find(|(n, _)| *n == name)
        .map(|(_, hash)| *hash)
        .ok_or_else(|| format!("{name}: no SHA-256 is pinned for this file"))?;
    let text = get(url)?;
    let actual = sha256_text(&text)?;
    if actual != expected {
        return Err(format!("{url}: expected SHA-256 {expected}, got {actual}"));
    }
    Ok(text)
}

/// `fetch`, tried a few times: some of the sources' servers are flaky.
fn retry(url: &str) -> Result<String> {
    let mut last = String::new();
    for _ in 0..6 {
        match fetch(url) {
            Ok(text) => return Ok(text),
            Err(e) => last = e,
        }
        std::thread::sleep(std::time::Duration::from_secs(3));
    }
    Err(last)
}

/// The IERS Conventions' nutation tables. Their server is flaky, so each is tried a few times.
fn nutation() -> Result {
    for t in ["5.3a", "5.3b"] {
        let url = format!(
            "https://iers-conventions.obspm.fr/content/chapter5/additional_info/tab{t}.txt"
        );
        let text = pinned_fetch(&format!("tab{t}.txt"), &url, &retry)?;
        write_file(&format!("data/iers-tab{t}.txt"), &text)?;
    }
    Ok(())
}

fn leap_seconds() -> Result {
    let text = fetch("https://data.iana.org/time-zones/tzdb/leap-seconds.list")?;
    write_file("data/leap-seconds.list", &text)
}

/// The fixed instants: 160 TT Julian dates spread over 1800–2200 by a fixed pseudo-random
/// sequence, and the Go version's test moment.
fn instants() -> Vec<f64> {
    const START: f64 = 2378496.5; // 1800-01-01
    const SPAN: f64 = 146097.0; // 400 years
    let mut x: u64 = 0x9E3779B97F4A7C15;
    let mut out = Vec::new();
    for _ in 0..160 {
        // splitmix64
        x = x.wrapping_add(0x9E3779B97F4A7C15);
        let mut z = x;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58476D1CE4E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D049BB133111EB);
        z ^= z >> 31;
        let u = (z >> 11) as f64 / (1u64 << 53) as f64;
        // Round to the second, so the instant is exact in the file.
        let jd = START + (u * SPAN * 86400.0).round() / 86400.0;
        out.push(jd);
    }
    out.push(2461329.259722222 + 69.18 / 86400.0); // 2026-10-15 18:14 UT, about, in TT
    out
}

fn positions() -> Result {
    let jds = instants();
    let mut eop = Eop::default();
    let mut out = String::from(
        "# JPL Horizons' apparent geocentric positions at TT instants: ecliptic longitude and\n\
         # latitude of date (quantity 31), right ascension and declination (quantity 2),\n\
         # degrees, and range (quantity 20), au. Fetched by `cargo xtask fixtures`; don't edit.\n\
         # body\tjd_tt\tlon\tlat\tra\tdec\tdelta\n",
    );
    for (name, id) in BODIES {
        for chunk in jds.chunks(40) {
            let list: Vec<String> = chunk.iter().map(|jd| format!("{jd:.9}")).collect();
            let rows = horizons(
                id,
                &[
                    ("TLIST", &list.join("','")),
                    ("TLIST_TYPE", "JD"),
                    ("TIME_TYPE", "TT"),
                    ("TIME_DIGITS", "FRACSEC"),
                    ("QUANTITIES", "2,20,31"),
                    ("CAL_FORMAT", "JD"),
                ],
                &mut eop,
            )?;
            if rows.len() != chunk.len() {
                return Err(format!(
                    "{name}: {} rows for {} instants",
                    rows.len(),
                    chunk.len()
                ));
            }
            // Horizons returns the rows in time order, not the list's: each row's own Julian
            // date says which instant it is.
            for r in rows {
                // JD, (solar and lunar presence flags), RA, Dec, delta, deldot, lon, lat
                let jd: f64 = r[0]
                    .parse()
                    .map_err(|_| format!("{name}: bad date {:?}", r[0]))?;
                let jd = list
                    .iter()
                    .find(|l| (l.parse::<f64>().unwrap() - jd).abs() < 1e-7)
                    .ok_or_else(|| format!("{name}: row for {jd}, which wasn't asked for"))?;
                let nums: Vec<&String> = r[1..]
                    .iter()
                    .filter(|f| !f.is_empty() && f.parse::<f64>().is_ok())
                    .collect();
                let [ra, dec, delta, _deldot, lon, lat] = nums[..] else {
                    return Err(format!("{name}: unexpected row {r:?}"));
                };
                writeln!(out, "{name}\t{jd}\t{lon}\t{lat}\t{ra}\t{dec}\t{delta}").unwrap();
            }
        }
        eprintln!("fixtures: {name}");
    }
    write_file("tests/data/horizons/positions.tsv", &eop.stamp(&out)?)
}

/// Horizons' local apparent sidereal time (quantity 7) on the Greenwich meridian, at the TT
/// instants: the Earth's rotation, UT1 included.
fn sidereal() -> Result {
    let mut out = String::from(
        "# JPL Horizons' local apparent sidereal time (quantity 7) at 0° E, 0° N, hours, at TT\n\
         # instants. Fetched by `cargo xtask fixtures`; don't edit.\n# jd_tt\tLAST\n",
    );
    let jds = instants();
    let mut eop = Eop::default();
    for chunk in jds.chunks(40) {
        let list: Vec<String> = chunk.iter().map(|jd| format!("{jd:.9}")).collect();
        let rows = horizons_at(
            "10",
            "coord@399",
            &[
                ("COORD_TYPE", "GEODETIC"),
                ("SITE_COORD", "0,0,0"),
                ("TLIST", &list.join("','")),
                ("TLIST_TYPE", "JD"),
                ("TIME_TYPE", "TT"),
                ("QUANTITIES", "7"),
                ("CAL_FORMAT", "JD"),
            ],
            &mut eop,
        )?;
        for r in rows {
            let jd: f64 = r[0].parse().map_err(|_| format!("bad date {:?}", r[0]))?;
            let at = list
                .iter()
                .find(|l| (l.parse::<f64>().unwrap() - jd).abs() < 1e-7)
                .ok_or("a row that wasn't asked for")?;
            let last = r
                .iter()
                .rev()
                .find(|f| !f.is_empty())
                .ok_or("no sidereal time")?;
            writeln!(out, "{at}\t{last}").unwrap();
        }
    }
    write_file("tests/data/horizons/sidereal.tsv", &eop.stamp(&out)?)
}

/// Horizons' sunrises, sunsets and upper transits on the true visual horizon
/// (R_T_S_ONLY='TVH'), at sites and dates the tests use, polar days and nights included.
fn rise_set() -> Result {
    // Horizons marks a transit `t`, but `e` (elevation maximum) when the minute it falls in
    // rolls over, as on 2026-10-16 here: the row is a minute early and not a transit. On
    // 2026-10-18 to 20 the transit is at least 20 s clear of a minute edge at both sites (on
    // the 16th and 17th it is 5 to 7 s from one), so Horizons gives `t`.
    let sites = [
        ("Madison", "-89.4012,43.0731,0", "2026-10-18", "2026-10-21"),
        (
            "Springfield",
            "-89.64371,39.80172,0",
            "2026-10-18",
            "2026-10-21",
        ),
        (
            "Honolulu",
            "-157.85833,21.30694,0",
            "2026-07-01",
            "2026-07-04",
        ),
        (
            "Utqiagvik",
            "-156.7886,71.2906,0",
            "2026-05-08",
            "2026-05-14",
        ),
        (
            "Utqiagvik",
            "-156.7886,71.2906,0",
            "2026-11-14",
            "2026-11-20",
        ),
        ("Madison", "-89.4012,43.0731,0", "1850-03-19", "1850-03-22"),
        ("Madison", "-89.4012,43.0731,0", "2150-12-20", "2150-12-23"),
    ];
    let mut out = String::from(
        "# JPL Horizons' sunrises, sunsets and upper transits (true visual horizon, refracted upper\n\
         # limb), UT,\n\
         # one-minute steps. Fetched by `cargo xtask fixtures`; don't edit.\n# site\tlon,lat\tevent\tUT\n",
    );
    let mut eop = Eop::default();
    for (name, coord, start, stop) in sites {
        let rows = horizons_at(
            "10",
            "coord@399",
            &[
                ("COORD_TYPE", "GEODETIC"),
                ("SITE_COORD", coord),
                ("START_TIME", start),
                ("STOP_TIME", stop),
                ("STEP_SIZE", "1 m"),
                ("R_T_S_ONLY", "TVH"),
                ("QUANTITIES", "4"),
                ("TIME_DIGITS", "SECONDS"),
            ],
            &mut eop,
        )?;
        let (mut transits, mut below) = (0, 0);
        for r in rows {
            // "2026-Oct-15 12:12:31", flags ("r" rise, "s" set, "t" transit), ...
            let event = match r.get(2).map(|f| f.trim()) {
                Some("r") => "rise",
                Some("s") => "set",
                Some("t") => {
                    transits += 1;
                    "transit"
                }
                // Horizons marks the Sun's meridian passage below the horizon (polar night) as an
                // elevation maximum, and there is no upper transit to pin. Above it, `e` is a
                // transit it mislabelled: don't drop that quietly.
                Some("e") => {
                    let below_horizon = below_horizon(r.get(4).map(String::as_str))
                        .map_err(|e| format!("{name} {start}..{stop}: {e}: {r:?}"))?;
                    if !below_horizon {
                        return Err(format!(
                            "{name} {start}..{stop}: Horizons gave an elevation maximum above \
                             the horizon, not a transit: {r:?}; move the window off a minute edge"
                        ));
                    }
                    below += 1;
                    continue;
                }
                _ => continue,
            };
            writeln!(
                out,
                "{name}\t{}\t{event}\t{}",
                coord.rsplit_once(',').unwrap().0,
                r[0]
            )
            .unwrap();
        }
        // One meridian passage a day, outside the polar circle (where the Sun can skip a day).
        let lat: f64 = coord
            .split(',')
            .nth(1)
            .and_then(|l| l.parse().ok())
            .ok_or("bad site")?;
        let day = |date: &str| -> Result<f64> {
            let f: Vec<i32> = date.split('-').filter_map(|x| x.parse().ok()).collect();
            let [y, m, d] = f[..] else {
                return Err(format!("bad date {date}"));
            };
            Ok(jd(y, m, d))
        };
        let days = (day(stop)? - day(start)?).round() as usize;
        if lat.abs() < 66.0 && transits + below != days {
            return Err(format!(
                "{name} {start}..{stop}: {transits} transits ({below} below the horizon) for {days} days"
            ));
        }
    }
    write_file("tests/data/horizons/rise-set.tsv", &eop.stamp(&out)?)
}

/// Keeps a downloaded source under `local/usno/` (ignored by git), for `cargo xtask check-usno`.
fn keep(name: &str, text: &str) -> Result {
    write_file(&format!("{KEPT_DIR}/{name}"), text)
}

fn write_file(rel: &str, text: &str) -> Result {
    let path = root().join(rel);
    fs::create_dir_all(path.parent().unwrap()).map_err(|e| format!("{rel}: {e}"))?;
    fs::write(&path, text).map_err(|e| format!("{rel}: {e}"))?;
    println!("wrote {rel} ({} lines)", text.lines().count());
    Ok(())
}

/// Whether an `e` (elevation maximum) row's elevation field is below the horizon. A missing or
/// unparsable field is an error, not "below": it must not be dropped quietly.
fn below_horizon(elevation: Option<&str>) -> Result<bool> {
    let field = elevation.ok_or("the elevation maximum row has no elevation field")?;
    let degrees: f64 = field
        .trim()
        .parse()
        .map_err(|_| format!("the elevation maximum row's elevation is unparsable: {field:?}"))?;
    Ok(degrees < 0.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    const GOOD: &str = "header\n\
        EOP file: eop.261208.p270306\n\
        EOP coverage: DATA-BASED 1962-JAN-20 TO 2026-DEC-08. PREDICTS-> 2027-MAR-05\n\
        $$SOE\n 1, 2.5 ,x\n\n 3,4,5\n$$EOE\ntrailer\n";

    #[test]
    fn a_good_horizons_response_parses() {
        let (rows, file, coverage) = parse_horizons(GOOD).unwrap();
        assert_eq!(rows, vec![vec!["1", "2.5", "x"], vec!["3", "4", "5"]]);
        assert_eq!(file, "eop.261208.p270306");
        assert!(coverage.starts_with("DATA-BASED"), "{coverage}");
    }

    #[test]
    fn an_error_page_with_multibyte_text_at_2000_bytes_is_an_error() {
        // 1999 ASCII bytes, then a 2-byte char straddling byte 2000.
        let text = format!("{}é tail", "a".repeat(1999));
        assert!(parse_horizons(&text).is_err());
    }

    #[test]
    fn an_end_marker_before_the_start_marker_is_an_error() {
        let text = "EOP file: a\nEOP coverage: b\n$$EOE\n$$SOE\n1,2\n";
        assert!(parse_horizons(text).is_err());
    }

    #[test]
    fn eop_values_must_be_short_printable_ascii() {
        let ok = |v: &str| eop_value("k", v.to_string());
        assert!(ok("eop.261208.p270306").is_ok());
        assert!(ok("DATA-BASED 1962-JAN-20 TO 2026-DEC-08. PREDICTS-> 2027-MAR-05").is_ok());
        assert!(ok(&"a".repeat(EOP_VALUE_MAX)).is_ok());
        assert!(ok("").is_err());
        assert!(ok(&"a".repeat(EOP_VALUE_MAX + 1)).is_err());
        assert!(ok("caf\u{e9}").is_err());
        assert!(ok("a\tb").is_err());
        assert!(ok("a\u{1b}[31mb").is_err());
        assert!(ok("a\rb").is_err());
    }

    #[test]
    fn a_bad_eop_header_fails_the_parse() {
        let text = GOOD.replace("eop.261208.p270306", "eop.\u{1b}[31m");
        assert!(parse_horizons(&text).is_err());
        let text = GOOD.replace("EOP file: eop.261208.p270306", "EOP file:");
        assert!(parse_horizons(&text).is_err());
    }

    #[test]
    fn an_excerpt_stops_on_a_char_boundary() {
        assert_eq!(excerpt("abc", 2000), "abc");
        assert_eq!(excerpt("a\u{e9}b", 2), "a");
        assert_eq!(excerpt("a\u{e9}b", 3), "a\u{e9}");
    }

    // Unix only: xtask's fixture work runs on Unix dev machines, and the hash goes through shasum.
    #[cfg(unix)]
    #[test]
    fn a_tampered_cached_swiss_file_is_refused_and_deleted() {
        let dir = std::env::temp_dir().join(format!("xtask-swiss-cached-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("sepl_18.se1"), b"not the real bytes").unwrap();
        // Like the real closure: a file already there is left alone.
        let skip = |_: &str, to: &std::path::Path| -> Result {
            if to.exists() {
                Ok(())
            } else {
                Err("would download".to_string())
            }
        };
        let err = swiss_file(&dir, "sepl_18.se1", &skip).unwrap_err();
        assert!(err.contains("sepl_18.se1"), "{err}");
        assert!(err.contains("expected SHA-256 ca1393ce"), "{err}");
        assert!(err.contains("got "), "{err}");
        assert!(!dir.join("sepl_18.se1").exists());
        let _ = fs::remove_dir_all(&dir);
    }

    // Unix only: xtask's fixture work runs on Unix dev machines, and the hash goes through shasum.
    #[cfg(unix)]
    #[test]
    fn a_swiss_download_with_wrong_bytes_is_refused_and_deleted() {
        let dir = std::env::temp_dir().join(format!("xtask-swiss-new-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let wrong = |url: &str, to: &std::path::Path| -> Result {
            assert!(url.contains(SWISS_COMMIT), "{url}");
            fs::write(to, b"wrong").map_err(|e| e.to_string())
        };
        let err = swiss_file(&dir, "seas_18.se1", &wrong).unwrap_err();
        assert!(
            err.contains("seas_18.se1") && err.contains("911a60ed"),
            "{err}"
        );
        assert!(!dir.join("seas_18.se1").exists());
        let _ = fs::remove_dir_all(&dir);
    }

    // Unix only: xtask's fixture work runs on Unix dev machines, and the hash goes through shasum.
    #[cfg(unix)]
    #[test]
    fn a_swiss_source_archive_with_wrong_bytes_is_refused_and_deleted() {
        let dir = std::env::temp_dir().join(format!("xtask-swiss-src-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let wrong = |url: &str, to: &std::path::Path| -> Result {
            assert!(url.contains(SWISS_SRC_COMMIT), "{url}");
            assert!(
                url.starts_with("https://codeload.github.com/aloistr/swisseph/"),
                "{url}"
            );
            fs::write(to, b"wrong").map_err(|e| e.to_string())
        };
        let err = swiss_source(&dir, &wrong).unwrap_err();
        assert!(
            err.contains("swisseph-src.tar.gz") && err.contains("expected SHA-256 3fc81e72"),
            "{err}"
        );
        assert!(!dir.join("swisseph-src.tar.gz").exists());
        // Nothing was unpacked.
        assert!(!dir.join("src").exists());
        let _ = fs::remove_dir_all(&dir);
    }

    /// A `.tar.gz` of the folder `top`, filled by `fill`, in a temp folder of the test's own.
    #[cfg(unix)]
    fn test_archive(
        name: &str,
        fill: impl Fn(&std::path::Path),
    ) -> (std::path::PathBuf, std::path::PathBuf) {
        let dir = std::env::temp_dir().join(format!("xtask-tar-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("in/top")).unwrap();
        fill(&dir.join("in/top"));
        let archive = dir.join("a.tar.gz");
        run_command(
            Command::new("/usr/bin/tar")
                .env("COPYFILE_DISABLE", "1")
                .arg("-czf")
                .arg(&archive)
                .arg("-C")
                .arg(dir.join("in"))
                .arg("top"),
        )
        .unwrap();
        (dir, archive)
    }

    #[cfg(unix)]
    fn checked(name: &str, fill: impl Fn(&std::path::Path)) -> Result {
        let (dir, archive) = test_archive(name, fill);
        let result = check_archive(&archive, "top");
        let _ = fs::remove_dir_all(&dir);
        result
    }

    #[cfg(unix)]
    fn link(top: &std::path::Path, name: &str, target: &str) {
        std::os::unix::fs::symlink(target, top.join(name)).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn an_archive_with_files_folders_and_an_inside_link_passes() {
        checked("good", |top| {
            fs::write(top.join("LICENSE"), "text").unwrap();
            fs::create_dir(top.join("doc")).unwrap();
            fs::write(top.join("doc/a -> b"), "a file may be named so").unwrap();
            link(top, "LICENSE.TXT", "LICENSE");
        })
        .unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn an_archive_link_with_an_absolute_target_is_refused() {
        checked("absolute", |top| link(top, "l", "/etc/hosts")).unwrap_err();
    }

    #[cfg(unix)]
    #[test]
    fn an_archive_link_with_dot_dot_in_its_target_is_refused() {
        checked("up", |top| link(top, "l", "../outside")).unwrap_err();
        checked("up-inside", |top| link(top, "l", "doc/../../x")).unwrap_err();
    }

    #[cfg(unix)]
    #[test]
    fn an_archive_with_a_hard_link_or_a_pipe_is_refused() {
        checked("hard", |top| {
            fs::write(top.join("a"), "text").unwrap();
            fs::hard_link(top.join("a"), top.join("b")).unwrap();
        })
        .unwrap_err();
        checked("pipe", |top| {
            run_command(Command::new("/usr/bin/mkfifo").arg(top.join("p"))).unwrap();
        })
        .unwrap_err();
    }

    #[cfg(unix)]
    #[test]
    fn an_archive_name_that_could_be_misread_is_refused() {
        // In a listing this link reads like one named `a` with the target `b -> c`.
        checked("arrow-name", |top| link(top, "a -> b", "c")).unwrap_err();
        checked("arrow-target", |top| link(top, "a", "b -> /c")).unwrap_err();
        checked("newline", |top| {
            fs::write(top.join("a\nb"), "text").unwrap();
        })
        .unwrap_err();
        checked("newline-link", |top| link(top, "l", "a\n/b")).unwrap_err();
    }

    #[test]
    fn an_archive_entry_with_dot_dot_is_refused() {
        let top = swiss_src_top();
        let check = |names: &str| {
            let long: String = names.lines().map(|n| format!("-rw-r--r-- {n}\n")).collect();
            check_archive_entries(names, &long, &top)
        };
        let ok = format!("{top}/\n{top}/sweph.c\n{top}/doc/a.md\n");
        assert!(check(&ok).is_ok());
        for bad in [
            format!("{top}/../evil"),
            format!("{top}/a/../../evil"),
            "../evil".to_string(),
            "/etc/passwd".to_string(),
            "other/sweph.c".to_string(),
        ] {
            let err = check(&format!("{ok}{bad}\n")).unwrap_err();
            assert!(err.contains(&bad), "{err}");
        }
        assert!(check_archive_entries(&ok, "-rw-r--r-- x\n", &top).is_err());
    }

    #[test]
    fn the_driver_is_run_by_cargo_in_its_own_target_dir() {
        let work = std::path::Path::new("/w/target/swisseph");
        let src = work.join("src/swisseph-x");
        let paths =
            ["/w/jpl", "/w/ephe", "/w/instants.txt", "/w/out.tsv"].map(std::path::Path::new);
        let cmd = driver_command("houses", work, &src, &paths);
        let args: Vec<_> = cmd
            .get_args()
            .map(|a| a.to_string_lossy().into_owned())
            .collect();
        let manifest = root()
            .join("xtask/swiss/Cargo.toml")
            .to_string_lossy()
            .into_owned();
        assert_eq!(
            args,
            [
                "run",
                "--release",
                "--locked",
                "--manifest-path",
                &manifest,
                "--",
                "houses",
                "/w/jpl",
                "/w/ephe",
                "/w/instants.txt",
                "/w/out.tsv",
            ]
        );
        let env = |k: &str| {
            cmd.get_envs()
                .find(|(name, _)| *name == k)
                .and_then(|(_, v)| v.map(std::path::PathBuf::from))
        };
        assert_eq!(env("CARGO_TARGET_DIR"), Some(work.join("build")));
        assert_eq!(env("SWISS_SRC"), Some(src));
    }

    // Unix only: the hash goes through shasum.
    #[cfg(unix)]
    #[test]
    fn a_tampered_cached_jpl_file_is_refused_and_deleted() {
        let dir = std::env::temp_dir().join(format!("xtask-jpl-cached-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let to = dir.join("de440.eph");
        fs::write(&to, b"not the real bytes").unwrap();
        let skip = |_: &str, _: &std::path::Path| -> Result { Ok(()) };
        let err = checked_download(&to, JPL_URL, JPL_SHA256, &skip).unwrap_err();
        assert!(
            err.contains("de440.eph") && err.contains("expected SHA-256 29915576"),
            "{err}"
        );
        assert!(!to.exists());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn an_unpinned_swiss_file_is_refused() {
        let dir = std::env::temp_dir();
        let never = |_: &str, _: &std::path::Path| -> Result { panic!("downloaded") };
        assert!(swiss_file(&dir, "other.se1", &never).is_err());
    }

    // Unix only: the hash goes through shasum.
    #[cfg(unix)]
    #[test]
    fn a_static_input_that_differs_from_its_pin_is_refused() {
        let url = "https://example.test/ELP_MAIN.S1";
        let wrong = |_: &str| -> Result<String> { Ok("not the real text".to_string()) };
        let err = pinned_fetch("ELP_MAIN.S1", url, &wrong).unwrap_err();
        assert!(err.contains(url), "{err}");
        assert!(err.contains("expected SHA-256 3602147c"), "{err}");
        assert!(err.contains("got "), "{err}");
    }

    // Unix only: the hash goes through shasum.
    #[cfg(unix)]
    #[test]
    fn fetched_text_is_hashed_by_its_bytes() {
        let text = "abc\n";
        assert_eq!(
            sha256_text(text).unwrap(),
            "edeaaff3f1774ad2888673770c6d64097e391bc362d7d6fb34982ddf0efd18cb"
        );
    }

    #[test]
    fn an_unpinned_static_input_is_refused_before_fetching() {
        let never = |_: &str| -> Result<String> { panic!("fetched") };
        assert!(pinned_fetch("VSOP87E.nep", "https://example.test/x", &never).is_err());
    }

    #[test]
    fn the_no_ephemeris_excerpt_is_escaped() {
        let err = parse_horizons("bad \u{1b}[31m response").unwrap_err();
        assert!(!err.contains('\u{1b}'), "{err:?}");
        assert!(err.contains("\\u{1b}"), "{err}");
    }

    #[test]
    fn a_missing_marker_is_an_error() {
        assert!(parse_horizons("EOP file: a\n$$SOE\n1,2\n").is_err());
        assert!(parse_horizons("nothing here").is_err());
    }

    #[test]
    fn a_negative_elevation_is_below_the_horizon() {
        assert_eq!(below_horizon(Some("-12.5")), Ok(true));
    }

    #[test]
    fn zero_and_positive_elevations_are_not_below() {
        assert_eq!(below_horizon(Some("0.0")), Ok(false));
        assert_eq!(below_horizon(Some("34.2")), Ok(false));
    }

    #[test]
    fn a_padded_elevation_is_trimmed() {
        assert_eq!(below_horizon(Some("  -3.2 ")), Ok(true));
    }

    #[test]
    fn a_missing_elevation_is_an_error() {
        assert!(below_horizon(None).is_err());
    }

    #[test]
    fn an_empty_or_non_numeric_elevation_is_an_error() {
        let e = below_horizon(Some("n.a.")).unwrap_err();
        assert!(e.contains("n.a."), "{e}");
        assert!(below_horizon(Some("")).is_err());
        assert!(below_horizon(Some("  ")).is_err());
    }
}
