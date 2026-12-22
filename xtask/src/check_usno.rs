//! `cargo xtask check-usno [DIR]`: the Earth-rotation data files against the source files they
//! were made from.
//!
//! `cargo xtask fixtures usno` keeps the three downloads under `local/usno/` and records each
//! one's SHA-256 in the header of the data file made from it. This task reads the kept
//! sources again, with parsing of its own (nothing here calls the generator's), and compares
//! every row of the three data files: dates, values as decimal strings, and the I/P flags,
//! with no row missing or extra.

use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;

use crate::fixtures::sha256_text;
use crate::{Result, root};

/// Where the generator keeps the downloaded sources, relative to the repository's root.
pub const KEPT_DIR: &str = "local/usno";
pub const C04_FILE: &str = "EOP_20_C04_one_file_1962-now.txt";
pub const DELTAT_FILE: &str = "deltat.data";
pub const FINALS_FILE: &str = "finals2000A.all";

const C04_DATA: &str = "data/iers-ut1-utc.tsv";
const DELTAT_DATA: &str = "data/usno-tt-ut1.tsv";
const FINALS_DATA: &str = "data/iers-bulletin-a.tsv";

/// The header line that ties a data file to its source: `source_line` writes it, `header_sha`
/// reads it.
pub fn source_line(file: &str, sha256: &str, fetched: &str) -> String {
    format!("# source SHA-256 {sha256} ({file}, fetched {fetched} UTC)\n")
}

/// One row, keyed by its modified Julian day (the files' dates are all 0h, so whole days).
#[derive(Debug, Clone, PartialEq)]
struct Row {
    mjd: i64,
    value: String,
    flag: Option<String>,
}

impl Row {
    fn jd(&self) -> String {
        format!("{}.5", self.mjd + 2_400_000)
    }
}

/// Days since 1970-01-01 of a proleptic Gregorian date, in integers (Hinnant's algorithm).
fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y.rem_euclid(400);
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

/// The modified Julian day of a calendar date, or `None` if it isn't one.
fn mjd_of(y: i64, m: i64, d: i64) -> Option<i64> {
    let days = [
        31,
        28 + i64::from(leap(y)),
        31,
        30,
        31,
        30,
        31,
        31,
        30,
        31,
        30,
        31,
    ];
    if !(1..=12).contains(&m) || d < 1 || d > days[usize::try_from(m - 1).ok()?] {
        return None;
    }
    Some(days_from_civil(y, m, d) + 40_587)
}

fn leap(y: i64) -> bool {
    (y % 4 == 0 && y % 100 != 0) || y % 400 == 0
}

/// Whether `s` is a plain decimal: an optional sign, digits, an optional point and digits.
fn is_decimal(s: &str) -> bool {
    let t = s.strip_prefix(['-', '+']).unwrap_or(s);
    let (int, frac) = t.split_once('.').unwrap_or((t, ""));
    let digits = |p: &str| p.bytes().all(|b| b.is_ascii_digit());
    !(int.is_empty() && frac.is_empty()) && digits(int) && digits(frac)
}

/// A decimal in one canonical spelling, so that the same number written with or without
/// trailing zeros compares equal (the generator passes Bulletin A's values through `f64`,
/// which prints the shortest digits that read back the same). Digits only; no rounding. A
/// string that isn't a decimal comes back unchanged.
fn canonical(s: &str) -> String {
    if !is_decimal(s) {
        return s.to_string();
    }
    let (neg, t) = match s.strip_prefix('-') {
        Some(t) => (true, t),
        None => (false, s.strip_prefix('+').unwrap_or(s)),
    };
    let (int, frac) = t.split_once('.').unwrap_or((t, ""));
    let int = int.trim_start_matches('0');
    let frac = frac.trim_end_matches('0');
    let mut out = String::new();
    let zero = int.is_empty() && frac.is_empty();
    if neg && !zero {
        out.push('-');
    }
    out.push_str(if int.is_empty() { "0" } else { int });
    if !frac.is_empty() {
        out.push('.');
        out.push_str(frac);
    }
    out
}

fn require_increasing(file: &str, rows: &[Row]) -> Result {
    for w in rows.windows(2) {
        if w[1].mjd <= w[0].mjd {
            return Err(format!(
                "{file}: dates not increasing at {} then {}",
                w[0].jd(),
                w[1].jd()
            ));
        }
    }
    Ok(())
}

/// IERS EOP 20 C04: whitespace-separated, year, month, day, hour, MJD, x, y, UT1 − UTC, …
/// The rows for the first of each month, value as written. The date is taken from the first
/// three fields.
fn c04_source(text: &str) -> Result<Vec<Row>> {
    let mut rows = Vec::new();
    for (n, line) in text.lines().enumerate() {
        let f: Vec<&str> = line.split_whitespace().collect();
        if line.starts_with('#') || f.len() < 8 {
            continue;
        }
        let (Ok(y), Ok(m), Ok(d)) = (
            f[0].parse::<i64>(),
            f[1].parse::<i64>(),
            f[2].parse::<i64>(),
        ) else {
            continue;
        };
        let mjd = mjd_of(y, m, d).ok_or_else(|| format!("{C04_FILE} line {}: bad date", n + 1))?;
        if d != 1 {
            continue;
        }
        if !is_decimal(f[7]) {
            return Err(format!(
                "{C04_FILE} line {}: UT1-UTC `{}` is not a decimal",
                n + 1,
                f[7]
            ));
        }
        rows.push(Row {
            mjd,
            value: f[7].to_string(),
            flag: None,
        });
    }
    require_increasing(C04_FILE, &rows)?;
    Ok(rows)
}

/// USNO `deltat.data`: `year month day TT-UT1`. The rows after MJD `after`, value as written.
fn deltat_source(text: &str, after: i64) -> Result<Vec<Row>> {
    let mut rows = Vec::new();
    for (n, line) in text.lines().enumerate() {
        let f: Vec<&str> = line.split_whitespace().collect();
        let [y, m, d, v] = f[..] else { continue };
        let (Ok(y), Ok(m), Ok(d)) = (y.parse::<i64>(), m.parse::<i64>(), d.parse::<i64>()) else {
            continue;
        };
        let mjd =
            mjd_of(y, m, d).ok_or_else(|| format!("{DELTAT_FILE} line {}: bad date", n + 1))?;
        if mjd <= after {
            continue;
        }
        if !is_decimal(v) {
            return Err(format!(
                "{DELTAT_FILE} line {}: TT-UT1 `{v}` is not a decimal",
                n + 1
            ));
        }
        rows.push(Row {
            mjd,
            value: v.to_string(),
            flag: None,
        });
    }
    require_increasing(DELTAT_FILE, &rows)?;
    Ok(rows)
}

/// USNO `finals2000A.all`, fixed columns (1-based): the date as YYMMDD in 1–6, the MJD in
/// 8–15, UT1 − UTC's flag in 58 (I rapid, P predicted) and its value in 59–68. The rows with
/// an I or P flag after MJD `after`. Every such row's two-digit-year date must agree with its
/// MJD, whatever its place.
fn finals_source(text: &str, after: i64) -> Result<Vec<Row>> {
    let mut rows = Vec::new();
    for (n, line) in text.lines().enumerate() {
        let at = n + 1;
        if line.len() < 68 || !line.is_ascii() {
            continue;
        }
        let flag = line[57..58].trim();
        if flag != "I" && flag != "P" {
            continue;
        }
        let mjd_text = line[7..15].trim();
        let (whole, frac) = mjd_text.split_once('.').unwrap_or((mjd_text, ""));
        let mjd: i64 = whole
            .parse()
            .map_err(|_| format!("{FINALS_FILE} line {at}: bad MJD `{mjd_text}`"))?;
        if !frac.bytes().all(|b| b == b'0') {
            return Err(format!(
                "{FINALS_FILE} line {at}: MJD `{mjd_text}` is not a whole day"
            ));
        }
        let part = |a: usize, b: usize| line[a..b].trim().parse::<i64>();
        let (Ok(yy), Ok(m), Ok(d)) = (part(0, 2), part(2, 4), part(4, 6)) else {
            return Err(format!("{FINALS_FILE} line {at}: unreadable YYMMDD date"));
        };
        // The file starts in 1973 and runs past 2000: two candidate centuries, one MJD.
        if ![1900, 2000]
            .iter()
            .any(|c| mjd_of(c + yy, m, d) == Some(mjd))
        {
            return Err(format!(
                "{FINALS_FILE} line {at}: the date {} (YYMMDD) disagrees with MJD {mjd}",
                &line[0..6]
            ));
        }
        let dut = line[58..68].trim();
        if !is_decimal(dut) {
            return Err(format!(
                "{FINALS_FILE} line {at}: UT1-UTC `{dut}` is not a decimal"
            ));
        }
        if mjd > after {
            rows.push(Row {
                mjd,
                value: dut.to_string(),
                flag: Some(flag.to_string()),
            });
        }
    }
    require_increasing(FINALS_FILE, &rows)?;
    Ok(rows)
}

/// A data file's rows: tab-separated, `jd`, value and, with `flagged`, the flag.
fn data_rows(file: &str, text: &str, flagged: bool) -> Result<Vec<Row>> {
    let mut rows = Vec::new();
    for (n, line) in text.lines().enumerate() {
        if line.starts_with('#') || line.trim().is_empty() {
            continue;
        }
        let f: Vec<&str> = line.split('\t').collect();
        let want = 2 + usize::from(flagged);
        if f.len() != want {
            return Err(format!(
                "{file} line {}: {} fields, not {want}",
                n + 1,
                f.len()
            ));
        }
        let int = f[0]
            .strip_suffix(".5")
            .and_then(|j| j.parse::<i64>().ok())
            .ok_or_else(|| format!("{file} line {}: bad Julian date `{}`", n + 1, f[0]))?;
        rows.push(Row {
            mjd: int - 2_400_000,
            value: f[1].to_string(),
            flag: flagged.then(|| f[2].to_string()),
        });
    }
    Ok(rows)
}

/// The SHA-256 a data file's header records, if it has the line.
fn header_sha(text: &str) -> Result<Option<String>> {
    for line in text.lines().take_while(|l| l.starts_with('#')) {
        if let Some(rest) = line.strip_prefix("# source SHA-256 ") {
            let hash = rest.split_whitespace().next().unwrap_or("");
            let ok =
                hash.len() == 64 && hash.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'));
            return if ok {
                Ok(Some(hash.to_string()))
            } else {
                Err(format!(
                    "the header's SHA-256 `{hash}` is not 64 hex digits"
                ))
            };
        }
    }
    Ok(None)
}

/// The differences between a data file's rows and its source's, in date order. With `loose`,
/// values compare as the same decimal number whatever trailing zeros; otherwise as the same
/// string.
fn differences(data: &[Row], source: &[Row], loose: bool) -> Vec<String> {
    let mut diffs = Vec::new();
    let mut have: BTreeMap<i64, &Row> = BTreeMap::new();
    for r in data {
        if have.insert(r.mjd, r).is_some() {
            diffs.push(format!("{}: twice in the data file", r.jd()));
        }
    }
    let want: BTreeMap<i64, &Row> = source.iter().map(|r| (r.mjd, r)).collect();
    let same = |a: &str, b: &str| {
        if loose {
            canonical(a) == canonical(b)
        } else {
            a == b
        }
    };
    for (mjd, s) in &want {
        match have.get(mjd) {
            None => diffs.push(format!(
                "{}: missing from the data file (source: {}{})",
                s.jd(),
                s.value,
                s.flag
                    .as_deref()
                    .map(|f| format!(" {f}"))
                    .unwrap_or_default()
            )),
            Some(d) => {
                if !same(&d.value, &s.value) {
                    diffs.push(format!(
                        "{}: value {} in the data file, {} in the source",
                        s.jd(),
                        d.value,
                        s.value
                    ));
                }
                if d.flag != s.flag {
                    diffs.push(format!(
                        "{}: flag {:?} in the data file, {:?} in the source",
                        s.jd(),
                        d.flag.as_deref().unwrap_or(""),
                        s.flag.as_deref().unwrap_or("")
                    ));
                }
            }
        }
    }
    for (mjd, d) in &have {
        if !want.contains_key(mjd) {
            diffs.push(format!(
                "{}: extra in the data file (value {})",
                d.jd(),
                d.value
            ));
        }
    }
    diffs.sort();
    diffs
}

/// What a passing check found.
#[derive(Debug, PartialEq)]
struct Checked {
    rows: usize,
    /// Whether the header's SHA-256 was there and matched.
    hash_checked: bool,
}

/// One data file against its source: the header's hash (when it has one) and every row.
/// `Err` holds one message per difference.
fn check_file(
    data_text: &str,
    flagged: bool,
    loose: bool,
    source_text: &str,
    source: &[Row],
    label: &str,
) -> std::result::Result<Checked, Vec<String>> {
    let mut diffs = Vec::new();
    let mut hash_checked = false;
    match header_sha(data_text) {
        Err(e) => diffs.push(e),
        Ok(None) => {}
        Ok(Some(recorded)) => match sha256_text(source_text) {
            Err(e) => diffs.push(e),
            Ok(actual) if actual == recorded => hash_checked = true,
            Ok(actual) => diffs.push(format!(
                "the kept source's SHA-256 is {actual}, the header records {recorded}"
            )),
        },
    }
    let rows = match data_rows(label, data_text, flagged) {
        Ok(rows) => rows,
        Err(e) => {
            diffs.push(e);
            return Err(diffs);
        }
    };
    diffs.extend(differences(&rows, source, loose));
    if diffs.is_empty() {
        Ok(Checked {
            rows: rows.len(),
            hash_checked,
        })
    } else {
        Err(diffs)
    }
}

fn read(path: &std::path::Path, what: &str) -> Result<String> {
    fs::read_to_string(path).map_err(|e| {
        format!(
            "{}: {e} ({what}; `cargo xtask fixtures usno` keeps the sources in {KEPT_DIR}/)",
            path.display()
        )
    })
}

/// `cargo xtask check-usno [DIR]`.
pub fn run(args: &[&str]) -> Result {
    let dir = match args {
        [] => root().join(KEPT_DIR),
        [dir] => PathBuf::from(dir),
        _ => return Err("usage: cargo xtask check-usno [DIR]".to_string()),
    };
    let c04 = read(&dir.join(C04_FILE), "kept source")?;
    let deltat = read(&dir.join(DELTAT_FILE), "kept source")?;
    let finals = read(&dir.join(FINALS_FILE), "kept source")?;

    // The three series follow each other: each starts after the one before ends.
    let c04_rows = c04_source(&c04)?;
    let after_c04 = c04_rows
        .last()
        .ok_or("no first-of-month rows in the C04 file")?
        .mjd;
    let deltat_rows = deltat_source(&deltat, after_c04)?;
    let after_deltat = deltat_rows.last().map_or(after_c04, |r| r.mjd);
    let finals_rows = finals_source(&finals, after_deltat)?;

    let mut failed = 0;
    let checks = [
        (C04_DATA, C04_FILE, false, false, &c04, &c04_rows),
        (
            DELTAT_DATA,
            DELTAT_FILE,
            false,
            false,
            &deltat,
            &deltat_rows,
        ),
        (FINALS_DATA, FINALS_FILE, true, true, &finals, &finals_rows),
    ];
    for (data_file, source_file, flagged, loose, source_text, source) in checks {
        let data = read(&root().join(data_file), "data file")?;
        match check_file(&data, flagged, loose, source_text, source, data_file) {
            Ok(c) => {
                let hash = if c.hash_checked {
                    "SHA-256 matches"
                } else {
                    eprintln!(
                        "warning: {data_file} has no SHA-256 line in its header; hash not checked"
                    );
                    "no SHA-256 in the header"
                };
                println!(
                    "ok {data_file}: {} rows match {source_file}; {hash}",
                    c.rows
                );
            }
            Err(diffs) => {
                failed += 1;
                eprintln!(
                    "DIFFERS {data_file} from {source_file}: {} difference(s)",
                    diffs.len()
                );
                for d in diffs.iter().take(20) {
                    eprintln!("  {d}");
                }
                if diffs.len() > 20 {
                    eprintln!("  ... and {} more", diffs.len() - 20);
                }
            }
        }
    }
    if failed > 0 {
        return Err(format!("{failed} data file(s) differ from their source"));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    const C04: &str = "\
# a header line
  Date  Hour  MJD x y UT1-UTC
1962   1   1   0  37665  0.1  0.2  0.0326338  0.001
1962   1   2   0  37666  0.1  0.2  0.0320000  0.001
1962   2   1   0  37696  0.1  0.2  0.0297323  0.001
";
    const C04_DATA: &str =
        "# header\n# jd_utc\tUT1-UTC\n2437665.5\t0.0326338\n2437696.5\t0.0297323\n";

    // `after` for the others: the last first-of-month, 1962-02-01.
    const DELTAT: &str = "\
 1962  2  1  34.0000
 1962  3  1  34.1000
 1962  4  1  34.2500
";
    const DELTAT_DATA: &str = "# h\n2437724.5\t34.1000\n2437755.5\t34.2500\n";

    /// A `finals2000A.all` line: YYMMDD, MJD, flag and UT1 - UTC at their columns.
    fn finals_line(ymd: &str, mjd: &str, flag: &str, dut: &str) -> String {
        format!("{ymd} {mjd:>8}{}{flag}{dut:>10}  0.0001", " ".repeat(42))
    }

    fn finals() -> String {
        [
            finals_line("620401", "37755.00", "I", "0.0100000"),
            finals_line("620402", "37756.00", "I", "-0.0236470"),
            finals_line("261220", "61394.00", "P", "-0.0300000"),
            finals_line("991231", "51543.00", " ", ""),
        ]
        .join("\n")
            + "\n"
    }
    const FINALS_DATA: &str = "# h\n# jd_utc\tUT1-UTC\tflag\n2437755.5\t0.01\tI\n2437756.5\t-0.023647\tI\n2461394.5\t-0.03\tP\n";

    fn check(
        data: &str,
        flagged: bool,
        loose: bool,
        source: &str,
        rows: &[Row],
    ) -> std::result::Result<Checked, Vec<String>> {
        check_file(data, flagged, loose, source, rows, "data")
    }

    #[test]
    fn calendar_dates_become_mjds_in_integers() {
        assert_eq!(mjd_of(1962, 1, 1), Some(37665));
        assert_eq!(mjd_of(2000, 1, 1), Some(51544));
        assert_eq!(mjd_of(2026, 12, 20), Some(61394));
        assert_eq!(mjd_of(2026, 2, 29), None);
        assert_eq!(mjd_of(2000, 2, 29), Some(51603));
    }

    #[test]
    fn decimals_are_compared_by_digits() {
        assert_eq!(canonical("-0.0236470"), "-0.023647");
        assert_eq!(canonical("0.0100000"), "0.01");
        assert_eq!(canonical("-0.0000"), "0");
        assert_eq!(canonical("+1.50"), "1.5");
        assert_eq!(canonical("12.0"), "12");
        assert_ne!(canonical("0.0100001"), canonical("0.01"));
        assert!(!is_decimal("1e-3") && !is_decimal("") && !is_decimal("-"));
    }

    #[test]
    fn a_c04_file_matches_its_data() {
        let src = c04_source(C04).unwrap();
        assert_eq!(src.len(), 2, "only the first of each month");
        let ok = check(C04_DATA, false, false, C04, &src).unwrap();
        assert_eq!(
            ok,
            Checked {
                rows: 2,
                hash_checked: false
            }
        );
    }

    #[test]
    fn a_deltat_file_matches_its_data() {
        let src = deltat_source(DELTAT, 37696).unwrap();
        assert_eq!(src.len(), 2, "only the rows after the C04 series");
        let ok = check(DELTAT_DATA, false, false, DELTAT, &src).unwrap();
        assert_eq!(ok.rows, 2);
    }

    #[test]
    fn a_finals_file_matches_its_data_with_values_by_digits() {
        let text = finals();
        let src = finals_source(&text, 37754).unwrap();
        assert_eq!(
            src.len(),
            3,
            "I and P rows after the cut-off; the blank flag is not one"
        );
        // The data file has -0.023647 where the source has -0.0236470.
        assert_eq!(check(FINALS_DATA, true, true, &text, &src).unwrap().rows, 3);
        // Strictly, as the C04 and deltat values are, it would differ.
        assert!(check(FINALS_DATA, true, false, &text, &src).is_err());
    }

    #[test]
    fn a_changed_value_is_found() {
        let src = c04_source(C04).unwrap();
        let data = C04_DATA.replace("0.0297323", "0.0297324");
        let diffs = check(&data, false, false, C04, &src).unwrap_err();
        assert_eq!(diffs.len(), 1, "{diffs:?}");
        assert!(
            diffs[0].contains("2437696.5") && diffs[0].contains("0.0297324"),
            "{diffs:?}"
        );
        // A trailing zero is a difference where values are verbatim.
        let data = DELTAT_DATA.replace("34.1000", "34.1");
        let src = deltat_source(DELTAT, 37696).unwrap();
        assert!(check(&data, false, false, DELTAT, &src).is_err());
    }

    #[test]
    fn a_changed_date_is_a_missing_and_an_extra_row() {
        let src = c04_source(C04).unwrap();
        let data = C04_DATA.replace("2437696.5", "2437697.5");
        let diffs = check(&data, false, false, C04, &src).unwrap_err();
        assert_eq!(diffs.len(), 2, "{diffs:?}");
        assert!(
            diffs.iter().any(|d| d.contains("2437696.5: missing")),
            "{diffs:?}"
        );
        assert!(
            diffs.iter().any(|d| d.contains("2437697.5: extra")),
            "{diffs:?}"
        );
    }

    #[test]
    fn a_missing_row_and_an_extra_row_are_found() {
        let src = deltat_source(DELTAT, 37696).unwrap();
        let missing = "# h\n2437724.5\t34.1000\n";
        let diffs = check(missing, false, false, DELTAT, &src).unwrap_err();
        assert_eq!(diffs.len(), 1);
        assert!(diffs[0].contains("2437755.5: missing"), "{diffs:?}");
        let extra = format!("{DELTAT_DATA}2437786.5\t34.3000\n");
        let diffs = check(&extra, false, false, DELTAT, &src).unwrap_err();
        assert_eq!(diffs.len(), 1);
        assert!(diffs[0].contains("2437786.5: extra"), "{diffs:?}");
        let twice = format!("{DELTAT_DATA}2437755.5\t34.2500\n");
        assert!(check(&twice, false, false, DELTAT, &src).is_err());
    }

    #[test]
    fn a_changed_flag_is_found() {
        let text = finals();
        let src = finals_source(&text, 37754).unwrap();
        let data = FINALS_DATA.replace("-0.03\tP", "-0.03\tI");
        let diffs = check(&data, true, true, &text, &src).unwrap_err();
        assert_eq!(diffs.len(), 1, "{diffs:?}");
        assert!(
            diffs[0].contains("2461394.5") && diffs[0].contains("flag"),
            "{diffs:?}"
        );
    }

    #[test]
    fn a_finals_date_that_disagrees_with_its_mjd_is_an_error() {
        let text = finals_line("620402", "37757.00", "I", "0.0100000");
        let err = finals_source(&text, 0).unwrap_err();
        assert!(err.contains("disagrees with MJD 37757"), "{err}");
        let text = finals_line("620402", "37756.50", "I", "0.0100000");
        assert!(
            finals_source(&text, 0)
                .unwrap_err()
                .contains("not a whole day")
        );
    }

    #[test]
    fn malformed_data_files_are_errors() {
        assert!(data_rows("d", "2437665.5\t0.1\textra\n", false).is_err());
        assert!(data_rows("d", "2437665.0\t0.1\n", false).is_err());
        assert!(data_rows("d", "2437665.5\t0.1\n", true).is_err());
    }

    #[test]
    fn the_header_line_round_trips() {
        let hash = "ab".repeat(32);
        let line = source_line("deltat.data", &hash, "2026-12-22");
        assert!(line.starts_with("# source SHA-256 ") && line.ends_with("UTC)\n"));
        assert_eq!(
            header_sha(&format!("# a\n{line}2437665.5\t0.1\n")).unwrap(),
            Some(hash)
        );
        assert_eq!(header_sha("# a\n# b\n").unwrap(), None);
        assert!(header_sha("# source SHA-256 nothex (x)\n").is_err());
    }

    // Unix only: the hash goes through shasum.
    #[cfg(unix)]
    #[test]
    fn the_header_hash_must_match_the_kept_source() {
        let src = c04_source(C04).unwrap();
        let hash = sha256_text(C04).unwrap();
        let data = format!("{}{C04_DATA}", source_line(C04_FILE, &hash, "2026-12-22"));
        let ok = check(&data, false, false, C04, &src).unwrap();
        assert!(ok.hash_checked);
        let changed = format!("{C04}1962   3   1   0  37724  0.1  0.2  0.0  0.001\n");
        let diffs = check(&data, false, false, &changed, &src).unwrap_err();
        assert!(diffs[0].contains("SHA-256"), "{diffs:?}");
    }
}
