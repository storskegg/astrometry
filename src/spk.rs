//! JPL SPK files: the DAF container and its Chebyshev segments (types 2 and 3), as JPL's DE
//! ephemerides are distributed (de440.bsp and the like). A malformed file gives an error,
//! never a panic.

use std::collections::HashSet;
use std::fmt;
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;
use std::sync::Mutex;

/// A segment's summary.
#[derive(Clone, Copy, Debug)]
struct Segment {
    /// TDB seconds past J2000.
    start: f64,
    end: f64,
    target: i32,
    center: i32,
    kind: i32,
    /// Its first and last 8-byte words, 1-based.
    begin: usize,
    finish: usize,
    /// From its trailer: the first record's start, each record's span and size, the count.
    init: f64,
    interval: f64,
    record_size: usize,
    records: usize,
}

/// A run of a type 2 segment's records: each record's coefficients, x then y then z, `n`
/// each, the first record starting at `init` (TDB seconds past J2000), each `interval`
/// seconds long.
#[derive(Clone, Debug)]
pub struct Records {
    pub target: i32,
    pub center: i32,
    pub init: f64,
    pub interval: f64,
    pub n: usize,
    pub records: Vec<Vec<f64>>,
}

/// An SPK file, read on demand.
#[derive(Debug)]
pub struct Spk {
    file: Mutex<File>,
    /// The file's length in bytes, from when it was opened.
    len: u64,
    segments: Vec<Segment>,
    /// The last record read, by segment index and record number.
    cache: Mutex<Option<(usize, usize, Vec<f64>)>>,
}

/// An SPK file that couldn't be read, or a request it can't answer.
#[derive(Debug)]
pub enum Error {
    Io(std::io::Error),
    Format(String),
    NoSegment { target: i32, center: i32, jd: f64 },
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::Io(e) => write!(f, "spk: {e}"),
            Error::Format(why) => write!(f, "spk: {why}"),
            Error::NoSegment { target, center, jd } => {
                write!(
                    f,
                    "spk: no segment for {target} relative to {center} at JD {jd}"
                )
            }
        }
    }
}

impl std::error::Error for Error {}

impl From<std::io::Error> for Error {
    fn from(e: std::io::Error) -> Error {
        Error::Io(e)
    }
}

const RECORD: usize = 1024;

fn f64_at(b: &[u8], i: usize) -> f64 {
    f64::from_le_bytes(b[i..i + 8].try_into().expect("eight bytes"))
}

fn i32_at(b: &[u8], i: usize) -> i32 {
    i32::from_le_bytes(b[i..i + 4].try_into().expect("four bytes"))
}

/// A word count or address from the file: whole, finite and not negative.
fn whole(x: f64) -> Option<usize> {
    (x.is_finite() && x >= 0.0).then_some(x as usize)
}

fn format_err(why: &str) -> Error {
    Error::Format(why.into())
}

impl Spk {
    pub fn open(path: impl AsRef<Path>) -> Result<Spk, Error> {
        let mut file = File::open(path)?;
        let len = file.metadata()?.len();
        if len < RECORD as u64 {
            return Err(format_err("file shorter than one record"));
        }
        let mut rec = vec![0u8; RECORD];
        file.read_exact(&mut rec)?;
        if &rec[..8] != b"DAF/SPK " {
            return Err(Error::Format("not an SPK file".into()));
        }
        if &rec[88..96] != b"LTL-IEEE" {
            return Err(Error::Format("not little-endian IEEE".into()));
        }
        let (nd, ni) = (i32_at(&rec, 8) as usize, i32_at(&rec, 12) as usize);
        if (nd, ni) != (2, 6) {
            return Err(Error::Format(format!("ND {nd}, NI {ni}; want 2 and 6")));
        }
        let mut next = usize::try_from(i32_at(&rec, 76))
            .map_err(|_| format_err("negative summary record number"))?;
        let summary_doubles = nd + ni.div_ceil(2);
        let most = (RECORD - 24) / (summary_doubles * 8);
        let mut seen = HashSet::new();
        let mut segments = Vec::new();
        while next != 0 {
            // A repeated record is a loop; so at most one visit per record of the file.
            if !seen.insert(next) {
                return Err(format_err("summary records loop"));
            }
            let end = next
                .checked_mul(RECORD)
                .filter(|end| *end as u64 <= len)
                .ok_or_else(|| format_err("summary record past the end of the file"))?;
            file.seek(SeekFrom::Start((end - RECORD) as u64))?;
            file.read_exact(&mut rec)?;
            let count = whole(f64_at(&rec, 16))
                .filter(|count| *count <= most)
                .ok_or_else(|| format_err("summary count doesn't fit its record"))?;
            for i in 0..count {
                let o = 24 + i * summary_doubles * 8;
                let ints = |k: usize| i32_at(&rec, o + 16 + 4 * k);
                // A negative address becomes 0, which a type 2 or 3 segment is refused for.
                let address = |k: usize| usize::try_from(ints(k)).unwrap_or(0);
                segments.push(Segment {
                    start: f64_at(&rec, o),
                    end: f64_at(&rec, o + 8),
                    target: ints(0),
                    center: ints(1),
                    kind: ints(3),
                    begin: address(4),
                    finish: address(5),
                    init: 0.0,
                    interval: 0.0,
                    record_size: 0,
                    records: 0,
                });
            }
            next = whole(f64_at(&rec, 0)).ok_or_else(|| format_err("bad summary record number"))?;
        }
        let spk = Spk {
            file: Mutex::new(file),
            len,
            segments,
            cache: Mutex::new(None),
        };
        let mut segments = spk.segments.clone();
        for s in &mut segments {
            if !matches!(s.kind, 2 | 3) {
                continue;
            }
            let components = if s.kind == 2 { 3 } else { 6 };
            let trailer = s
                .finish
                .checked_sub(3)
                .filter(|at| *at > s.begin && s.begin >= 1)
                .ok_or_else(|| format_err("segment addresses out of order"))?;
            let t = spk.words(trailer, 4)?;
            let record_size = whole(t[2]).filter(|n| *n >= 2 + components);
            let records = whole(t[3]).filter(|n| *n >= 1);
            let (Some(record_size), Some(records)) = (record_size, records) else {
                return Err(format_err("segment has no records or too small a record"));
            };
            if !(t[0].is_finite() && t[1].is_finite() && t[1] > 0.0) {
                return Err(format_err("segment interval isn't a positive number"));
            }
            // The records have to fit between the segment's start and its trailer.
            if records
                .checked_mul(record_size)
                .is_none_or(|words| words > trailer - s.begin)
            {
                return Err(format_err("segment records overrun the segment"));
            }
            (s.init, s.interval, s.record_size, s.records) = (t[0], t[1], record_size, records);
        }
        Ok(Spk { segments, ..spk })
    }

    /// `n` words from word `at` (1-based).
    fn words(&self, at: usize, n: usize) -> Result<Vec<f64>, Error> {
        let past = at
            .checked_sub(1)
            .and_then(|from| Some((from, from.checked_add(n)?.checked_mul(8)?)))
            .filter(|(_, end)| *end as u64 <= self.len)
            .ok_or_else(|| format_err("word address outside the file"))?;
        let mut b = vec![0u8; n * 8];
        let mut file = self.file.lock().expect("not poisoned");
        file.seek(SeekFrom::Start((past.0 * 8) as u64))?;
        file.read_exact(&mut b)?;
        Ok((0..n).map(|i| f64_at(&b, i * 8)).collect())
    }

    /// The position (km) and velocity (km/s) of `target` relative to `center` at TDB Julian
    /// date `jd`, in the file's frame (ICRF for the DE ephemerides).
    pub fn state(&self, target: i32, center: i32, jd: f64) -> Result<([f64; 3], [f64; 3]), Error> {
        self.state_after(target, center, jd, 0.0)
    }

    /// As [`Spk::state`], `secs` seconds after `jd`, the two kept apart until they're seconds
    /// past J2000 (see [`crate::source::Source::state_after`]).
    pub fn state_after(
        &self,
        target: i32,
        center: i32,
        jd: f64,
        secs: f64,
    ) -> Result<([f64; 3], [f64; 3]), Error> {
        let et = (jd - 2451545.0) * 86400.0 + secs;
        let (i, s) = self
            .segments
            .iter()
            .enumerate()
            .find(|(_, s)| s.target == target && s.center == center && s.start <= et && et <= s.end)
            .ok_or(Error::NoSegment { target, center, jd })?;
        if !matches!(s.kind, 2 | 3) {
            return Err(Error::Format(format!(
                "segment type {} isn't Chebyshev",
                s.kind
            )));
        }
        let r = (((et - s.init) / s.interval).floor() as usize).min(s.records - 1);
        let mut cache = self.cache.lock().expect("not poisoned");
        let hit = matches!(&*cache, Some((ci, cr, _)) if *ci == i && *cr == r);
        if !hit {
            let at = r
                .checked_mul(s.record_size)
                .and_then(|o| o.checked_add(s.begin))
                .ok_or_else(|| format_err("record address overflows"))?;
            let words = self.words(at, s.record_size)?;
            *cache = Some((i, r, words));
        }
        let rec = &cache.as_ref().expect("filled").2;
        let (mid, radius) = (rec[0], rec[1]);
        if !(radius.is_finite() && radius > 0.0) {
            return Err(format_err("record radius isn't a positive number"));
        }
        let components = if s.kind == 2 { 3 } else { 6 };
        let n = (s.record_size - 2) / components;
        let x = (et - mid) / radius;
        Ok(crate::cheb::with_polynomials(x, n, |t, dt| {
            let (mut pos, mut vel) = ([0.0; 3], [0.0; 3]);
            for c in 0..3 {
                let coef = &rec[2 + c * n..2 + (c + 1) * n];
                pos[c] = crate::cheb::sum(coef, t);
                vel[c] = if s.kind == 3 {
                    crate::cheb::sum(&rec[2 + (3 + c) * n..2 + (4 + c) * n], t)
                } else {
                    crate::cheb::sum(coef, dt) / radius
                };
            }
            (pos, vel)
        }))
    }

    /// The Chebyshev records of `target` relative to `center` that cover TDB Julian dates
    /// `from` to `to`, from one type 2 segment, for re-encoding.
    pub fn records(&self, target: i32, center: i32, from: f64, to: f64) -> Result<Records, Error> {
        let (et0, et1) = ((from - 2451545.0) * 86400.0, (to - 2451545.0) * 86400.0);
        let s = self
            .segments
            .iter()
            .find(|s| s.target == target && s.center == center && s.start <= et0 && et1 <= s.end)
            .ok_or(Error::NoSegment {
                target,
                center,
                jd: from,
            })?;
        if s.kind != 2 {
            return Err(Error::Format(format!("segment type {}, want 2", s.kind)));
        }
        let first = (((et0 - s.init) / s.interval).floor() as usize).min(s.records);
        let last = (((et1 - s.init) / s.interval).ceil() as usize).clamp(first, s.records);
        let n = (s.record_size - 2) / 3;
        let mut records = Vec::with_capacity(last - first);
        for r in first..last {
            let at = r
                .checked_mul(s.record_size)
                .and_then(|o| o.checked_add(s.begin))
                .ok_or_else(|| format_err("record address overflows"))?;
            let words = self.words(at, s.record_size)?;
            let (mid, radius) = (words[0], words[1]);
            let start = s.init + r as f64 * s.interval;
            if (mid - (start + s.interval / 2.0)).abs() > 1e-6
                || (radius - s.interval / 2.0).abs() > 1e-6
            {
                return Err(Error::Format(format!("record {r} isn't evenly spaced")));
            }
            records.push(words[2..].to_vec());
        }
        Ok(Records {
            target,
            center,
            init: s.init + first as f64 * s.interval,
            interval: s.interval,
            n,
            records,
        })
    }

    /// The span the file covers for `target` relative to `center`, as TDB Julian dates.
    pub fn span(&self, target: i32, center: i32) -> Option<(f64, f64)> {
        let s: Vec<&Segment> = self
            .segments
            .iter()
            .filter(|s| s.target == target && s.center == center)
            .collect();
        let start = s.iter().map(|s| s.start).fold(f64::INFINITY, f64::min);
        let end = s.iter().map(|s| s.end).fold(f64::NEG_INFINITY, f64::max);
        (!s.is_empty()).then(|| (2451545.0 + start / 86400.0, 2451545.0 + end / 86400.0))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn put_f64(b: &mut [u8], at: usize, v: f64) {
        b[at..at + 8].copy_from_slice(&v.to_le_bytes());
    }

    fn put_i32(b: &mut [u8], at: usize, v: i32) {
        b[at..at + 4].copy_from_slice(&v.to_le_bytes());
    }

    /// Word `w` (1-based) as a byte offset.
    fn word(w: usize) -> usize {
        (w - 1) * 8
    }

    /// A three-record file: the header, a summary record with one type 2 segment, and its
    /// data (one record of one coefficient each for x, y, z: 1, 2, 3).
    fn valid() -> Vec<u8> {
        let mut b = vec![0u8; 3 * RECORD];
        b[..8].copy_from_slice(b"DAF/SPK ");
        put_i32(&mut b, 8, 2);
        put_i32(&mut b, 12, 6);
        put_i32(&mut b, 76, 2);
        b[88..96].copy_from_slice(b"LTL-IEEE");
        let s = RECORD;
        put_f64(&mut b, s + 16, 1.0);
        put_f64(&mut b, s + 24, -100.0);
        put_f64(&mut b, s + 32, 100.0);
        for (k, v) in [1, 0, 1, 2, 257, 265].into_iter().enumerate() {
            put_i32(&mut b, s + 40 + 4 * k, v);
        }
        for (k, v) in [0.0, 100.0, 1.0, 2.0, 3.0].into_iter().enumerate() {
            put_f64(&mut b, word(257 + k), v);
        }
        for (k, v) in [-100.0, 200.0, 5.0, 1.0].into_iter().enumerate() {
            put_f64(&mut b, word(262 + k), v);
        }
        b
    }

    /// Removes its file when dropped.
    struct Temp(std::path::PathBuf);

    impl Drop for Temp {
        fn drop(&mut self) {
            let _ = std::fs::remove_file(&self.0);
        }
    }

    fn write(name: &str, bytes: &[u8]) -> Temp {
        let path =
            std::env::temp_dir().join(format!("astrometry-spk-{}-{name}.bsp", std::process::id()));
        // create_new refuses a path that exists, a symlink included.
        let mut file = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&path)
            .unwrap_or_else(|e| panic!("can't create {}: {e}", path.display()));
        let temp = Temp(path);
        std::io::Write::write_all(&mut file, bytes).expect("temp file");
        temp
    }

    /// Opens the file and asks for a state; the first error either gives.
    fn failure(name: &str, bytes: &[u8]) -> Error {
        let file = write(name, bytes);
        match Spk::open(&file.0) {
            Err(e) => e,
            Ok(spk) => spk
                .state(1, 0, 2451545.0)
                .expect_err("a malformed file should give an error"),
        }
    }

    fn assert_format(name: &str, bytes: &[u8]) {
        let e = failure(name, bytes);
        assert!(matches!(e, Error::Format(_)), "{name}: {e:?}");
    }

    #[test]
    fn a_valid_file_reads() {
        let file = write("valid", &valid());
        let spk = Spk::open(&file.0).expect("opens");
        let (pos, vel) = spk.state(1, 0, 2451545.0).expect("state");
        assert_eq!((pos, vel), ([1.0, 2.0, 3.0], [0.0; 3]));
    }

    #[test]
    fn count_too_large() {
        let mut b = valid();
        put_f64(&mut b, RECORD + 16, 1000.0);
        assert_format("count", &b);
    }

    #[test]
    fn count_not_a_number() {
        let mut b = valid();
        put_f64(&mut b, RECORD + 16, f64::NAN);
        assert_format("count-nan", &b);
    }

    #[test]
    fn pointer_loop() {
        let mut b = valid();
        put_f64(&mut b, RECORD + 16, 0.0);
        put_f64(&mut b, RECORD, 2.0);
        assert_format("loop", &b);
    }

    #[test]
    fn longer_pointer_loop() {
        let mut b = valid();
        b.resize(4 * RECORD, 0);
        put_f64(&mut b, RECORD, 4.0);
        put_f64(&mut b, 3 * RECORD, 2.0);
        assert_format("loop2", &b);
    }

    #[test]
    fn negative_first_pointer() {
        let mut b = valid();
        put_i32(&mut b, 76, -1);
        assert_format("neg-first", &b);
    }

    #[test]
    fn negative_chain_pointer() {
        let mut b = valid();
        put_f64(&mut b, RECORD, -5.0);
        assert_format("neg-chain", &b);
    }

    #[test]
    fn pointer_past_the_end() {
        let mut b = valid();
        put_i32(&mut b, 76, 400);
        assert_format("past-end", &b);
    }

    #[test]
    fn finish_too_small() {
        for finish in [0, 2, 3, -7] {
            let mut b = valid();
            put_i32(&mut b, RECORD + 40 + 20, finish);
            assert_format(&format!("finish{finish}"), &b);
        }
    }

    #[test]
    fn begin_zero_or_negative() {
        for begin in [0, -3] {
            let mut b = valid();
            put_i32(&mut b, RECORD + 40 + 16, begin);
            assert_format(&format!("begin{begin}"), &b);
        }
    }

    #[test]
    fn word_address_past_the_end() {
        let mut b = valid();
        put_i32(&mut b, RECORD + 40 + 16, 10_000);
        put_i32(&mut b, RECORD + 40 + 20, 10_008);
        assert_format("words-past-end", &b);
    }

    #[test]
    fn trailer_past_the_end() {
        let mut b = valid();
        put_i32(&mut b, RECORD + 40 + 20, 100_000);
        assert_format("trailer-past-end", &b);
    }

    #[test]
    fn no_records() {
        let mut b = valid();
        put_f64(&mut b, word(265), 0.0);
        assert_format("no-records", &b);
    }

    #[test]
    fn bad_interval() {
        for (k, interval) in [0.0, -200.0, f64::NAN, f64::INFINITY]
            .into_iter()
            .enumerate()
        {
            let mut b = valid();
            put_f64(&mut b, word(263), interval);
            assert_format(&format!("interval{k}"), &b);
        }
    }

    #[test]
    fn bad_record_size() {
        for (k, size) in [0.0, 1.0, 4.0, 1e18, f64::MAX, -5.0, f64::NAN]
            .into_iter()
            .enumerate()
        {
            let mut b = valid();
            put_f64(&mut b, word(264), size);
            assert_format(&format!("size{k}"), &b);
        }
    }

    #[test]
    fn type_three_needs_six_components() {
        let mut b = valid();
        put_i32(&mut b, RECORD + 40 + 12, 3);
        assert_format("type3", &b);
    }

    #[test]
    fn more_records_than_words() {
        let mut b = valid();
        put_f64(&mut b, word(265), 1e15);
        assert_format("many-records", &b);
    }

    #[test]
    fn record_radius_zero() {
        for (k, radius) in [0.0, -100.0, f64::NAN, f64::INFINITY]
            .into_iter()
            .enumerate()
        {
            let mut b = valid();
            put_f64(&mut b, word(258), radius);
            assert_format(&format!("radius{k}"), &b);
        }
    }

    #[test]
    fn short_file() {
        assert_format("short", &valid()[..500]);
    }
}
