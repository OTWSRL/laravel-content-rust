//! Dates as people read and type them: in the application's time zone.
//!
//! Entries are stored with a moment in time. A form shows that moment, and takes one back, as a
//! date and a time of day in the zone `CONTENT_TIMEZONE` names, or in the site's, `ADMIN_TIMEZONE`.

use laravel::time::civil::DateTime;
use laravel::time::tz::TimeZone;
use laravel::time::{Timestamp, ZonedDateTime};

use otwdesign_admin::time_zone;

use crate::config::ContentConfig;

/// The form of a date-and-time field's value: `2026-12-22T14:30`.
const TYPED: &str = "%Y-%m-%dT%H:%M";

/// The application's time zone.
#[derive(Debug, Clone)]
pub(crate) struct Zone(TimeZone);

impl Zone {
    /// The zone `name` names in the time zone database, such as `Europe/Rome`.
    pub(crate) fn named(name: &str) -> Option<Self> {
        TimeZone::get(name).ok().map(Self)
    }

    /// The zone the application is set to: this package's own, or the site's where it has none. An unknown name stops the
    /// application when it starts, so here it never stands for the site's.
    pub(crate) fn of_application() -> Self {
        let config = laravel::config::config();

        Self::named(&config.section::<ContentConfig>().timezone).unwrap_or_else(|| Self(time_zone()))
    }

    /// The zone as the admin's fields take one.
    pub(crate) const fn zone(&self) -> &TimeZone {
        &self.0
    }

    pub(crate) fn local(&self, at: Timestamp) -> ZonedDateTime {
        at.to_zoned_datetime(self.0.clone())
    }

    /// Whether `typed` is a date and a time of day as a form sends one, whatever moment it names.
    pub(crate) fn is_typed(typed: &str) -> bool {
        DateTime::strptime(TYPED, typed).is_ok()
    }

    /// The moment a typed date and time names in this zone. Where the clocks go back and an
    /// hour comes twice, it is the first of the two; where they go forward and an hour is
    /// skipped, the time is read as if they hadn't yet.
    pub(crate) fn moment(&self, typed: &str) -> Option<Timestamp> {
        let local = DateTime::strptime(TYPED, typed).ok()?;

        local
            .to_zoned_datetime(self.0.clone())
            .ok()
            .map(|zoned| zoned.timestamp())
    }

    /// `at` as a date-and-time field shows it: `2026-12-22T14:30`.
    pub(crate) fn typed(&self, at: Timestamp) -> String {
        self.local(at).strftime(TYPED).to_string()
    }

    /// `at` as a list shows it, in WordPress's form: `2026/12/22 at 2:30 pm`.
    pub(crate) fn shown(&self, at: Timestamp) -> String {
        self.local(at).strftime("%Y/%m/%d at %-I:%M %P").to_string()
    }

    /// `at` as WordPress's Dashboard says it at `now`: `Today, 2:30 pm`, `Tomorrow, 9:00 am`, `Dec 22nd, 2:30 pm`, and
    /// with its year when that is another one.
    pub(crate) fn near(&self, at: Timestamp, now: Timestamp) -> String {
        let (local, now) = (self.local(at), self.local(now));
        let day = match local.date() {
            date if date == now.date() => "Today".to_owned(),
            date if now.date().tomorrow().is_ok_and(|tomorrow| date == tomorrow) => "Tomorrow".to_owned(),
            date => {
                let day = format!("{} {}{}", local.strftime("%b"), date.day(), ordinal(date.day()));
                if date.year() == now.date().year() {
                    day
                } else {
                    format!("{day} {}", date.year())
                }
            }
        };

        format!("{day}, {}", local.strftime("%-I:%M %P"))
    }

    /// The year and month `at` falls in, as one number: 202612.
    pub(crate) fn month(&self, at: Timestamp) -> i32 {
        let local = self.local(at);

        i32::from(local.year()) * 100 + i32::from(local.month())
    }
}

/// What English writes behind the number of a day.
const fn ordinal(day: i8) -> &'static str {
    match (day / 10, day % 10) {
        (1, _) => "th",
        (_, 1) => "st",
        (_, 2) => "nd",
        (_, 3) => "rd",
        _ => "th",
    }
}

const MONTHS: [&str; 12] = [
    "January",
    "February",
    "March",
    "April",
    "May",
    "June",
    "July",
    "August",
    "September",
    "October",
    "November",
    "December",
];

/// A month number such as 202612 as the "All dates" filter names it: `December 2026`.
pub(crate) fn month_label(month: i32) -> Option<String> {
    let name = MONTHS.get(usize::try_from(month.rem_euclid(100) - 1).ok()?)?;

    Some(format!("{name} {}", month.div_euclid(100)))
}

/// A month number as the filter's value in the address: `2026-12`.
pub(crate) fn month_key(month: i32) -> String {
    format!("{:04}-{:02}", month.div_euclid(100), month.rem_euclid(100))
}

/// The month number a filter value names, when it is one the filter could have offered.
pub(crate) fn month_from_key(key: &str) -> Option<i32> {
    let (year, month) = key.split_once('-')?;
    let plain = |text: &str, length: usize| text.len() == length && text.bytes().all(|byte| byte.is_ascii_digit());
    if !plain(year, 4) || !plain(month, 2) {
        return None;
    }
    let (year, month): (i32, i32) = (year.parse().ok()?, month.parse().ok()?);

    (1..=12).contains(&month).then_some(year * 100 + month)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn moment(text: &str) -> Timestamp {
        text.parse().unwrap()
    }

    #[test]
    fn a_typed_time_is_read_in_the_applications_zone() {
        let rome = Zone::named("Europe/Rome").unwrap();
        let utc = Zone::named("UTC").unwrap();

        // Rome is an hour ahead of UTC in winter and two in summer.
        assert_eq!(rome.moment("2026-12-22T14:30"), Some(moment("2026-12-22T13:30:00Z")));
        assert_eq!(rome.moment("2026-07-01T14:30"), Some(moment("2026-07-01T12:30:00Z")));
        assert_eq!(utc.moment("2026-12-22T14:30"), Some(moment("2026-12-22T14:30:00Z")));
        // And shown the same way back.
        assert_eq!(rome.typed(moment("2026-12-22T13:30:59Z")), "2026-12-22T14:30");
        assert_eq!(utc.typed(moment("2026-12-22T13:30:00Z")), "2026-12-22T13:30");
        assert_eq!(rome.shown(moment("2026-12-22T13:30:00Z")), "2026/12/22 at 2:30 pm");
        assert_eq!(rome.shown(moment("2026-12-22T08:05:00Z")), "2026/12/22 at 9:05 am");
        assert_eq!(utc.shown(moment("2026-12-22T00:00:00Z")), "2026/12/22 at 12:00 am");
    }

    #[test]
    fn a_time_near_now_is_said_as_people_say_it() {
        let rome = Zone::named("Europe/Rome").unwrap();
        // Half past midnight on the 31st in Rome, and still the 30th in UTC.
        let now = moment("2026-12-30T23:30:00Z");
        for (at, said) in [
            ("2026-12-30T23:00:00Z", "Today, 12:00 am"),
            ("2026-12-31T22:59:00Z", "Today, 11:59 pm"),
            ("2026-12-30T22:59:00Z", "Dec 30th, 11:59 pm"),
            ("2026-12-31T23:00:00Z", "Tomorrow, 12:00 am"),
            ("2027-01-01T23:00:00Z", "Jan 2nd 2027, 12:00 am"),
            ("2026-01-01T11:05:00Z", "Jan 1st, 12:05 pm"),
            ("2025-11-13T08:00:00Z", "Nov 13th 2025, 9:00 am"),
        ] {
            assert_eq!(rome.near(moment(at), now), said, "{at}");
        }
        for (day, end) in [
            (1, "st"),
            (2, "nd"),
            (3, "rd"),
            (4, "th"),
            (11, "th"),
            (12, "th"),
            (13, "th"),
            (21, "st"),
        ] {
            assert_eq!(ordinal(day), end, "{day}");
        }
        assert_eq!(
            (ordinal(22), ordinal(23), ordinal(30), ordinal(31)),
            ("nd", "rd", "th", "st")
        );
    }

    #[test]
    fn what_is_not_a_date_and_time_names_no_moment() {
        let utc = Zone::named("UTC").unwrap();

        for wrong in ["", "tomorrow", "2026-12-22", "2026-13-01T00:00", "2026-12-22T14:30Z"] {
            assert_eq!(utc.moment(wrong), None, "{wrong:?}");
            assert!(!Zone::is_typed(wrong), "{wrong:?}");
        }
        // A date and a time that names no moment the clock reaches is still a date and a time.
        assert!(Zone::is_typed("2026-12-22T14:30") && Zone::is_typed("9999-12-31T23:59"));
        assert_eq!(utc.moment("9999-12-31T23:59"), None);
        assert!(Zone::named("Mars/Olympus").is_none());
        assert!(Zone::named("").is_none());
    }

    #[test]
    fn an_hour_the_clocks_skip_or_repeat_still_names_one_moment() {
        let rome = Zone::named("Europe/Rome").unwrap();

        // 29 March 2026, 02:00 to 03:00, doesn't exist in Rome; 25 October, 02:00 to 03:00, comes twice.
        assert_eq!(rome.moment("2026-03-29T02:30"), Some(moment("2026-03-29T01:30:00Z")));
        assert_eq!(rome.moment("2026-10-25T02:30"), Some(moment("2026-10-25T00:30:00Z")));
        // Both moments of the repeated hour are shown as the same time of day.
        assert_eq!(rome.typed(moment("2026-10-25T00:30:00Z")), "2026-10-25T02:30");
        assert_eq!(rome.typed(moment("2026-10-25T01:30:00Z")), "2026-10-25T02:30");
    }

    #[test]
    fn a_month_is_the_one_the_applications_zone_is_in() {
        let rome = Zone::named("Europe/Rome").unwrap();
        let utc = Zone::named("UTC").unwrap();
        let new_year = moment("2026-12-31T23:30:00Z");

        // Half an hour before midnight in UTC is already January in Rome.
        assert_eq!(utc.month(new_year), 202_612);
        assert_eq!(rome.month(new_year), 202_701);
        assert_eq!(month_label(202_612).as_deref(), Some("December 2026"));
        assert_eq!(month_label(202_701).as_deref(), Some("January 2027"));
        assert_eq!(month_label(202_613), None);
        assert_eq!(month_label(202_600), None);
        assert_eq!(month_key(202_701), "2027-01");
        assert_eq!(month_from_key("2027-01"), Some(202_701));
        for wrong in [
            "",
            "2027",
            "2027-1",
            "2027-13",
            "2027-00",
            "27-01",
            "2027-01-01",
            "+027-01",
            "2027-0x",
        ] {
            assert_eq!(month_from_key(wrong), None, "{wrong:?}");
        }
    }
}
