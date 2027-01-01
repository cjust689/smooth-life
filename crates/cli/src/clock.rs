//! Local wall-clock time. Every time in `life.json` is in local seconds.

use std::time::{SystemTime, UNIX_EPOCH};

pub fn local_now() -> i64 {
    let utc = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() as i64);
    to_local(utc)
}

/// Turns a UTC time into local seconds, with the daylight saving rules that apply on that day.
#[cfg(windows)]
pub fn to_local(utc: i64) -> i64 {
    use smooth_life_core::date::{Date, DAY};
    use windows::Win32::Foundation::SYSTEMTIME;
    use windows::Win32::System::Time::SystemTimeToTzSpecificLocalTimeEx;

    let day = Date::of(utc);
    let secs = utc.rem_euclid(DAY);
    let given = SYSTEMTIME {
        wYear: day.y.clamp(1601, 9999) as u16,
        wMonth: day.m.into(),
        wDay: day.d.into(),
        wHour: (secs / 3600) as u16,
        wMinute: (secs / 60 % 60) as u16,
        wSecond: (secs % 60) as u16,
        ..Default::default()
    };
    let mut local = SYSTEMTIME::default();
    if unsafe { SystemTimeToTzSpecificLocalTimeEx(None, &given, &mut local) }.is_err() {
        return utc;
    }
    let day = Date::new(local.wYear.into(), local.wMonth as u8, local.wDay as u8);
    day.at(i64::from(local.wHour) * 60 + i64::from(local.wMinute)) + i64::from(local.wSecond)
}

/// Turns a UTC time into local seconds, with the daylight saving rules that apply on that day.
#[cfg(unix)]
pub fn to_local(utc: i64) -> i64 {
    let given = utc as libc::time_t;
    let mut local: libc::tm = unsafe { std::mem::zeroed() };
    if unsafe { libc::localtime_r(&given, &mut local) }.is_null() {
        return utc;
    }
    utc + local.tm_gmtoff
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_shift_to_local_time_is_a_real_time_zone() {
        for utc in [0, 1_735_700_000, 1_751_300_000, 1_798_800_000] {
            let shift = to_local(utc) - utc;
            assert!(shift.abs() <= 14 * 3600 && shift % 900 == 0, "{shift}");
        }
    }
}
