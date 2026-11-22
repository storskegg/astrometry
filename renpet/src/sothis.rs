//! Sirius's heliacal rising: the first morning of the year on which Sirius (Sopdet, Sothis) is
//! seen rising in the dawn after its weeks lost in the Sun's light. The Egyptians' observed New
//! Year, kept beside the schematic civil 1 Thoth ([`crate::civil`]), which drifts away from it
//! by a day in four years (the Sothic cycle).
//!
//! # The criterion
//!
//! Sirius is seen rising on a morning when, at the moment it reaches [`Visibility::star_altitude`]
//! (geometric: the centre of the star, no refraction), the Sun's altitude is at or below
//! `-arcus_visionis`. The heliacal rising is the first such morning after the stretch of
//! mornings on which Sirius was lost in the Sun's light.
//!
//! The default is an arcus visionis of 10°, to be set over about 9° to 11°, with Sirius at true
//! altitude 0° (R. Gautschy, "Der Stern Sirius im Alten Ägypten", *Zeitschrift für ägyptische
//! Sprache und Altertumskunde* 138 (2011) 116-131, doi:10.1524/zaes.2011.0010). The literature
//! ranges from about 8.7° to 9.2° (Pachner, from the observations of Borchardt and Neugebauer in
//! 1926) to about 11° (Ptolemy; B. E. Schaefer, "The heliacal rise of Sirius and ancient
//! Egyptian chronology", *Journal for the History of Astronomy* 31 (2000) 149-155). One degree
//! of arcus visionis moves the date by about four days.
//!
//! # The year and the range
//!
//! `year` is the proleptic Gregorian year (astronomical numbering: 1 BCE is 0) whose summer
//! holds the rising. Any year the source covers works: the built-in source is DE440 for
//! 1800-2200 and the analytical theories beyond, and near 1300 BCE (year -1299) the rising falls
//! about 19 July Julian at latitudes like Memphis's. Over millennia the precession model limits
//! the accuracy, to about a day at worst.
//!
//! Mornings are the days of the place's local mean solar time (UT plus longitude/15 hours), as
//! [`crate::hours::civil_date_at`] has it.

use astrometry::horizon::altitude;
use astrometry::source::{Body, Source};
use astrometry::stars::{self, Star};
use jiff::civil::Date;
use jiff::tz::TimeZone;
use jiff::{Span, Timestamp};

use crate::civil::{CivilDate, civil_date_of};
use crate::{Error, time};

ids_enum!(
    /// A place to watch from.
    Site,
    [
        /// The temple of Luxor, 25.6995 N, 32.6391 E, 76 m: it stands for Thebes (Waset).
        Luxor => ("site.luxor", "Wꜣst"),
        /// The obelisk of Senusret I, 30.1293 N, 31.3075 E, 25 m: Heliopolis (Iunu).
        Heliopolis => ("site.heliopolis", "Iwnw"),
    ]
);

impl Default for Site {
    fn default() -> Self {
        Site::Luxor
    }
}

impl Site {
    /// The latitude, degrees north.
    pub fn lat(self) -> f64 {
        match self {
            Site::Luxor => 25.6995,
            Site::Heliopolis => 30.1293,
        }
    }

    /// The longitude, degrees east.
    pub fn lon(self) -> f64 {
        match self {
            Site::Luxor => 32.6391,
            Site::Heliopolis => 31.3075,
        }
    }

    /// The height above sea level, metres. The altitudes are geocentric, so it doesn't enter
    /// the dates.
    pub fn elevation(self) -> f64 {
        match self {
            Site::Luxor => 76.0,
            Site::Heliopolis => 25.0,
        }
    }
}

/// When Sirius counts as seen, degrees.
#[derive(Clone, Copy, Debug, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct Visibility {
    /// How far below the horizon the Sun must be (its altitude at or below minus this) when
    /// Sirius rises: about 9 to 11.
    pub arcus_visionis: f64,
    /// The altitude of Sirius's centre that counts as its rising, geometric.
    pub star_altitude: f64,
}

/// The default: an arcus visionis of 10° (Gautschy 2011) with Sirius at altitude 0°.
pub const VISIBILITY: Visibility = Visibility {
    arcus_visionis: 10.0,
    star_altitude: 0.0,
};

impl Default for Visibility {
    fn default() -> Self {
        VISIBILITY
    }
}

/// Sirius's rising on the local mean solar morning `date`, and whether it is seen: `None` if
/// Sirius doesn't rise that day.
fn morning(
    src: &dyn Source,
    star: &Star,
    date: Date,
    site: Site,
    v: Visibility,
) -> Result<Option<(f64, bool)>, Error> {
    let (from, to) = mean_solar_day(date, site.lon())?;
    let (phi, east) = (site.lat().to_radians(), site.lon().to_radians());
    let events = stars::crossings(
        src,
        star,
        time::tt(from),
        time::tt(to),
        phi,
        east,
        v.star_altitude.to_radians(),
    )?;
    let Some(rise) = events.iter().find(|e| e.rising) else {
        return Ok(None);
    };
    let sun = altitude(src, Body::Sun, rise.tt, phi, east)?;
    Ok(Some((rise.tt, sun <= -v.arcus_visionis.to_radians())))
}

/// The moment of Sirius's heliacal rising in `year` (see the [module](self)) at `site`: the
/// first morning seen after the mornings lost in the Sun's light, as the instant Sirius rises
/// that morning, to the second. The morning is found by a coarse step of seven days, then day
/// by day. Errors with [`Error::NoHeliacalRising`] where the year has none (Sirius never rises,
/// or is never seen, or is seen all year), and [`Error::OutOfRange`] beyond the dates that can
/// be held.
pub fn heliacal_rising(
    src: &dyn Source,
    year: i32,
    site: Site,
    v: Visibility,
) -> Result<Timestamp, Error> {
    let (_, tt) = find(src, year, site, v)?;
    time::timestamp(tt)
}

/// The Egyptian day that begins at the sunrise ending the night of the rising: the civil date
/// of the morning's local mean solar date at `site`, since the observation is made just before
/// the sunrise that opens the day (see [`heliacal_rising`]).
pub fn rising_in_civil(
    src: &dyn Source,
    year: i32,
    site: Site,
    v: Visibility,
) -> Result<CivilDate, Error> {
    let (date, _) = find(src, year, site, v)?;
    Ok(civil_date_of(date))
}

/// The signed number of days from the nearest 1 Thoth to [`rising_in_civil`]'s date: positive
/// when the rising falls after 1 Thoth, in -182 to 182 (the day of the year less one, taken
/// the shorter way round the 365 days).
pub fn sothic_gap(src: &dyn Source, year: i32, site: Site, v: Visibility) -> Result<i32, Error> {
    let d = rising_in_civil(src, year, site, v)?;
    Ok(gap_of(i32::from(d.day.day_of_year())))
}

/// The gap of a day of the year (1-365) from 1 Thoth, in -182..=182.
fn gap_of(day_of_year: i32) -> i32 {
    let g = day_of_year - 1;
    if g > 182 { g - 365 } else { g }
}

/// The morning (its date) and the TT Julian date of Sirius's rising on it.
fn find(src: &dyn Source, year: i32, site: Site, v: Visibility) -> Result<(Date, f64), Error> {
    crate::check_coordinates(site.lat(), site.lon())?;
    let year = i16::try_from(year).map_err(|_| Error::OutOfRange)?;
    let jan1 = Date::new(year, 1, 1).map_err(|_| Error::OutOfRange)?;
    let days = i32::from(jan1.days_in_year());
    let star = stars::sirius();
    let on = |n: i32| -> Result<Option<(Date, f64, bool)>, Error> {
        let date = jan1
            .checked_add(Span::new().days(n))
            .map_err(|_| Error::OutOfRange)?;
        Ok(morning(src, &star, date, site, v)?.map(|(tt, seen)| (date, tt, seen)))
    };
    // The coarse steps to the first one seen after one lost, then day by day within it.
    let mut lost: Option<i32> = None;
    let mut n = 0;
    loop {
        let here = n.min(days - 1);
        if on(here)?.is_some_and(|m| m.2) {
            if let Some(p) = lost {
                for d in p + 1..=here {
                    if let Some((date, tt, true)) = on(d)? {
                        return Ok((date, tt));
                    }
                }
            }
            lost = None;
        } else {
            lost.get_or_insert(here);
        }
        if here == days - 1 {
            return Err(Error::NoHeliacalRising);
        }
        n += 7;
    }
}

/// Local mean solar time's offset from UT at longitude `lon` (degrees east), whole seconds.
fn mean_solar_offset(lon: f64) -> jiff::SignedDuration {
    jiff::SignedDuration::from_secs((lon / 15.0 * 3600.0).round() as i64)
}

/// The date of `t` in local mean solar time at longitude `lon`.
fn mean_solar_date(t: Timestamp, lon: f64) -> Result<Date, Error> {
    let local = t
        .checked_add(mean_solar_offset(lon))
        .map_err(|_| Error::OutOfRange)?;
    Ok(local.to_zoned(TimeZone::UTC).date())
}

/// Midnight to midnight of `date` in local mean solar time at longitude `lon`.
fn mean_solar_day(date: Date, lon: f64) -> Result<(Timestamp, Timestamp), Error> {
    let midnight = |d: Date| -> Result<Timestamp, Error> {
        let ut = d
            .to_zoned(TimeZone::UTC)
            .map_err(|_| Error::OutOfRange)?
            .timestamp();
        ut.checked_sub(mean_solar_offset(lon))
            .map_err(|_| Error::OutOfRange)
    };
    let next = date.tomorrow().map_err(|_| Error::OutOfRange)?;
    Ok((midnight(date)?, midnight(next)?))
}

#[cfg(test)]
mod tests {
    use super::*;
    use astrometry::source::Builtin;

    #[test]
    fn gaps_wrap() {
        assert_eq!(gap_of(1), 0);
        assert_eq!(gap_of(183), 182);
        assert_eq!(gap_of(184), -181);
        assert_eq!(gap_of(365), -1);
    }

    /// The Sun's altitude, degrees, as Sirius rises at `t`.
    fn sun_at(t: Timestamp, site: Site) -> f64 {
        altitude(
            &Builtin,
            Body::Sun,
            time::tt(t),
            site.lat().to_radians(),
            site.lon().to_radians(),
        )
        .unwrap()
        .to_degrees()
    }

    #[test]
    fn the_morning_is_seen_and_the_one_before_is_not() {
        for year in [-1299, 1000, 2000, 2026, 2100] {
            for site in Site::ALL {
                let t = heliacal_rising(&Builtin, year, site, VISIBILITY).unwrap();
                // To the second the instant is rounded, which the Sun moves 0.004° in.
                let sun = sun_at(t, site);
                assert!(sun <= -10.0 + 0.01, "{year} {site:?}: Sun at {sun}");
                let star = stars::sirius();
                let date = mean_solar_date(t, site.lon()).unwrap();
                let before = date.yesterday().unwrap();
                let (_, seen) = morning(&Builtin, &star, before, site, VISIBILITY)
                    .unwrap()
                    .unwrap();
                assert!(!seen, "{year} {site:?}: the morning before is seen");
            }
        }
    }

    #[test]
    fn the_civil_date_and_the_gap_agree() {
        for year in [-1299, 2026] {
            let t = heliacal_rising(&Builtin, year, Site::Luxor, VISIBILITY).unwrap();
            let date = mean_solar_date(t, Site::Luxor.lon()).unwrap();
            let c = rising_in_civil(&Builtin, year, Site::Luxor, VISIBILITY).unwrap();
            assert_eq!(c, civil_date_of(date));
            let gap = sothic_gap(&Builtin, year, Site::Luxor, VISIBILITY).unwrap();
            assert!((-182..=182).contains(&gap));
            let doy = i32::from(c.day.day_of_year());
            assert_eq!((doy - 1 - gap).rem_euclid(365), 0);
        }
    }

    #[test]
    fn the_south_sees_it_first() {
        for year in [-1299, 2026] {
            let l = heliacal_rising(&Builtin, year, Site::Luxor, VISIBILITY).unwrap();
            let h = heliacal_rising(&Builtin, year, Site::Heliopolis, VISIBILITY).unwrap();
            let days = (h.as_second() - l.as_second()) as f64 / 86_400.0;
            assert!((2.0..10.0).contains(&days), "{year}: {days}");
        }
    }

    #[test]
    fn the_arcus_moves_the_date() {
        let v = |a| Visibility {
            arcus_visionis: a,
            ..VISIBILITY
        };
        let a = heliacal_rising(&Builtin, 2026, Site::Luxor, v(9.0)).unwrap();
        let b = heliacal_rising(&Builtin, 2026, Site::Luxor, v(11.0)).unwrap();
        assert!(a < b);
    }

    #[test]
    fn out_of_range_is_an_error() {
        assert!(matches!(
            heliacal_rising(&Builtin, 1_000_000, Site::Luxor, VISIBILITY),
            Err(Error::OutOfRange)
        ));
    }
}
