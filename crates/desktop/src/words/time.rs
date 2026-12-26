//! Times and lengths in words.

use super::count;
use crate::graph::Ended;

pub fn ago(at: i64, now: i64) -> String {
    match (now - at).max(0) / 60 {
        _ if at == 0 => String::new(),
        0 => "Now".into(),
        m @ 1..60 => format!("{m} min"),
        m @ 60..1440 => format!("{} h", m / 60),
        m if m < 1440 * 60 => format!("{} d", m / 1440),
        m => format!("{} mo", m / 43_200),
    }
}

/// "40 s", "4 min" or "1 h 5 min".
pub fn lasts(seconds: i64) -> String {
    match (seconds / 3600, seconds % 3600 / 60) {
        (0, 0) => format!("{seconds} s"),
        (0, minutes) => format!("{minutes} min"),
        (hours, 0) => format!("{hours} h"),
        (hours, minutes) => format!("{hours} h {minutes} min"),
    }
}

/// "Thinking" while it runs, then "Thought for 3 s", or "Thought" when nobody knows how long it took.
pub fn thinking(running: bool, ms: Option<i64>) -> String {
    match ms {
        _ if running => "Thinking".into(),
        Some(ms) => format!("Thought for {}", lasts((ms.max(0) as u64).div_ceil(1000).max(1) as i64)),
        None => "Thought".into(),
    }
}

/// The end of a turn: "14:05 · 4 min".
pub fn ended(ended: &Ended, today: &str) -> String {
    let took = ended.seconds.filter(|s| *s > 0).map(lasts);
    [Some(clock(&ended.at, today)).filter(|at| !at.is_empty()), took]
        .into_iter()
        .flatten()
        .collect::<Vec<_>>()
        .join(" · ")
}

/// How long a step took: "1 min 20 s". Empty when nobody knows, and for less than a second.
pub fn took(ms: Option<i64>) -> String {
    match ms.unwrap_or_default() / 1000 {
        0 => String::new(),
        s @ 60..600 if s % 60 > 0 => format!("{} min {} s", s / 60, s % 60),
        s => lasts(s),
    }
}

/// What the agent did before a message: "Worked for 4 min · 3 files · 1 commit", without the time when nobody knows it.
/// `steps` says that it did more than change files. None when that is nothing worth a line.
// shortcut: this is the time between two messages, so waiting for a permission counts, subtract it once agents report it.
pub fn worked(seconds: Option<i64>, files: usize, commits: usize, steps: bool) -> Option<String> {
    let changed = files + commits > 0;
    let time = match seconds {
        Some(s) if s >= 60 || (s > 0 && (changed || steps)) => Some(format!("Worked for {}", lasts(s))),
        _ => (steps && !changed).then(|| "Worked".into()),
    };
    let done =
        [(files, "file"), (commits, "commit")].into_iter().filter(|(n, _)| *n > 0).map(|(n, thing)| count(n, thing));
    let all: Vec<String> = time.into_iter().chain(done).collect();
    (!all.is_empty()).then(|| all.join(" · "))
}

/// `2026-01-31 14:05` in full, for the pointer: `Saturday, 31 January 2026 at 14:05`.
pub fn moment(at: &str) -> String {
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
    const DAYS: [&str; 7] = ["Sunday", "Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday"];
    let Some((day, time)) = at.split_once(' ') else { return at.into() };
    let mut parts = day.split('-').filter_map(|p| p.parse::<usize>().ok());
    let (Some(year @ 1..), Some(month @ 1..=12), Some(date)) = (parts.next(), parts.next(), parts.next()) else {
        return at.into();
    };
    // Sakamoto's way: a year begins in March, so that a leap day is its last one.
    let y = if month < 3 { year - 1 } else { year };
    let weekday = (y + y / 4 - y / 100 + y / 400 + [0, 3, 2, 5, 0, 3, 5, 1, 4, 6, 2, 4][month - 1] + date) % 7;
    format!("{}, {date} {} {year} at {time}", DAYS[weekday], MONTHS[month - 1])
}

/// `2026-01-31` as `31 Jan`.
fn date(day: &str) -> Option<String> {
    const MONTHS: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
    let mut parts = day.split('-').filter_map(|p| p.parse::<usize>().ok());
    match (parts.next(), parts.next(), parts.next()) {
        (Some(_), Some(month @ 1..=12), Some(date)) => Some(format!("{date} {}", MONTHS[month - 1])),
        _ => None,
    }
}

/// `2026-01-31 14:05` as `14:05` today and `31 Jan, 14:05` on other days.
pub fn clock(at: &str, today: &str) -> String {
    match at.split_once(' ') {
        None => String::new(),
        Some((day, time)) if day == today => time.into(),
        Some((day, time)) => date(day).map_or(at.into(), |date| format!("{date}, {time}")),
    }
}

/// The same for the beginning of an hour, and `31 Jan` for a whole day.
pub fn time(begins: &str, today: &str) -> String {
    if begins.contains(' ') { clock(begins, today) } else { date(begins).unwrap_or_default() }
}

/// Without the day of an hour, for the axis of a chart.
pub fn time_short(begins: &str) -> String {
    begins.split_once(' ').map_or_else(|| time(begins, ""), |(_, hour)| hour.into())
}
