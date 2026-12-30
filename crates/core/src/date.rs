//! Lightweight proleptic Gregorian calendar math (Howard Hinnant's civil-from-days algorithm)
//! for local-time unix timestamps without external timezone crate dependencies.

pub const DAY: i64 = 86_400;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Date {
    pub y: i32,
    pub m: u8,
    pub d: u8,
}

impl Date {
    pub const fn new(y: i32, m: u8, d: u8) -> Self {
        Self { y, m, d }
    }

    /// Converts a local-time unix timestamp (seconds since 1970-01-01 00:00 local) to a civil date.
    pub fn of(local_secs: i64) -> Self {
        Self::from_days(local_secs.div_euclid(DAY))
    }

    /// Days since 1970-01-01.
    pub fn days(self) -> i64 {
        let y = self.y as i64 - if self.m <= 2 { 1 } else { 0 };
        let era = y.div_euclid(400);
        let yoe = y - era * 400;
        let m = self.m as i64;
        let doy = (153 * (m + if m > 2 { -3 } else { 9 }) + 2) / 5 + self.d as i64 - 1;
        let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
        era * 146_097 + doe - 719_468
    }

    pub fn from_days(z: i64) -> Self {
        let z = z + 719_468;
        let era = z.div_euclid(146_097);
        let doe = z - era * 146_097;
        let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
        let y = yoe + era * 400;
        let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
        let mp = (5 * doy + 2) / 153;
        let d = doy - (153 * mp + 2) / 5 + 1;
        let m = mp + if mp < 10 { 3 } else { -9 };
        let y = y + if m <= 2 { 1 } else { 0 };
        Self {
            y: y as i32,
            m: m as u8,
            d: d as u8,
        }
    }

    #[allow(clippy::should_implement_trait)]
    pub fn add(self, delta_days: i64) -> Self {
        Self::from_days(self.days() + delta_days)
    }

    /// Local unix timestamp at `mins_since_midnight` on this date.
    pub fn at(self, mins_since_midnight: i64) -> i64 {
        self.days() * DAY + mins_since_midnight * 60
    }

    /// Day of week: 0 = Monday .. 6 = Sunday.
    pub fn weekday(self) -> usize {
        (self.days() + 3).rem_euclid(7) as usize
    }

    pub fn weekday_name(self) -> &'static str {
        [
            "Monday",
            "Tuesday",
            "Wednesday",
            "Thursday",
            "Friday",
            "Saturday",
            "Sunday",
        ][self.weekday()]
    }

    pub fn weekday_short(self) -> &'static str {
        ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"][self.weekday()]
    }

    pub fn key(self) -> String {
        format!("{:04}-{:02}-{:02}", self.y, self.m, self.d)
    }

    pub fn parse(s: &str) -> Option<Self> {
        let mut parts = s.trim().split('-');
        let y: i32 = parts.next()?.parse().ok()?;
        let m: u8 = parts.next()?.parse().ok()?;
        let d: u8 = parts.next()?.parse().ok()?;
        if parts.next().is_some() || !(1..=12).contains(&m) || !(1..=31).contains(&d) {
            return None;
        }
        let date = Self::new(y, m, d);
        (Self::from_days(date.days()) == date).then_some(date)
    }
}

/// Minutes since local midnight (0..1440) for a local unix timestamp.
pub fn minutes(local_secs: i64) -> i64 {
    local_secs.rem_euclid(DAY) / 60
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn civil_date_roundtrip_and_weekday() {
        let d = Date::new(2026, 12, 30);
        assert_eq!(Date::from_days(d.days()), d);
        assert_eq!(d.key(), "2026-12-30");
        assert_eq!(Date::parse("2026-12-30"), Some(d));
        assert_eq!(Date::parse("2026-02-30"), None);
        assert_eq!(d.weekday_short(), "Wed");
        assert_eq!(Date::of(d.at(9 * 60 + 15)), d);
        assert_eq!(minutes(d.at(9 * 60 + 15)), 9 * 60 + 15);
    }
}
