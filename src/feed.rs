//! Turns a published Outlook ICS feed into one day's meetings.
//!
//! Everything ICS-specific stays in this module: unfolding, property splitting, TEXT unescaping,
//! time zones, recurrence, overrides, filters, and join links.

use std::collections::HashSet;
use std::fmt;

use chrono::{DateTime, NaiveDate, NaiveDateTime, NaiveTime, SecondsFormat, TimeDelta, TimeZone};
use chrono_tz::Tz;
use rrule::{RRule, Unvalidated};
use url::Url;

use crate::agenda::Meeting;
use crate::windows_zones;

#[derive(Debug, Default)]
pub struct Parsed {
    /// Sorted by start.
    pub meetings: Vec<Meeting>,
    pub skipped: Vec<Skipped>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Skipped {
    pub title: String,
    pub reason: SkipReason,
}

#[derive(Clone, Debug, PartialEq)]
pub enum SkipReason {
    /// A TZID that is neither a Windows name in the CLDR table nor an IANA name.
    UnknownTimeZone(String),
    BadDate(String),
    BadRecurrence(String),
}

impl fmt::Display for SkipReason {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            SkipReason::UnknownTimeZone(zone) => write!(f, "unknown time zone {zone}"),
            SkipReason::BadDate(value) => write!(f, "bad date {value}"),
            SkipReason::BadRecurrence(e) => write!(f, "bad recurrence: {e}"),
        }
    }
}

/// Returns the meetings that overlap `date` in the `local` zone, with times in `local`.
///
/// Free and all-day events are dropped. An event with an unknown time zone that would fall on
/// `date` if its times were UTC comes back in `skipped`.
pub fn meetings_on(ics: &str, date: NaiveDate, local: Tz) -> Parsed {
    let events = events(ics);
    let day = Day {
        start: resolve(local, date.and_time(NaiveTime::MIN)),
        end: resolve(local, (date + TimeDelta::days(1)).and_time(NaiveTime::MIN)),
    };
    // Every override replaces one generated occurrence, including a cancelled override that the
    // free filter drops later.
    let overridden: HashSet<(String, i64)> = events
        .iter()
        .filter_map(|ev| {
            let rid = ev.get("RECURRENCE-ID")?;
            let at = parse_time(&rid.value, rid.param("TZID"), local).ok()?;
            Some((ev.value("UID")?.to_owned(), at.timestamp()))
        })
        .collect();

    let mut parsed = Parsed::default();
    for ev in &events {
        if let Err(reason) = expand(ev, &day, local, &overridden, &mut parsed.meetings) {
            parsed.skipped.push(Skipped {
                title: title(ev),
                reason,
            });
        }
    }
    parsed.meetings.sort_by_key(|m| m.start);
    parsed
}

/// Counts the VEVENTs in a feed, for the setup screen's "Found <n> events".
pub fn event_count(ics: &str) -> usize {
    events(ics).len()
}

struct Day {
    start: DateTime<Tz>,
    end: DateTime<Tz>,
}

fn expand(
    ev: &Event,
    day: &Day,
    local: Tz,
    overridden: &HashSet<(String, i64)>,
    out: &mut Vec<Meeting>,
) -> Result<(), SkipReason> {
    let busy = ev.value("X-MICROSOFT-CDO-BUSYSTATUS").unwrap_or("BUSY");
    let all_day = ev
        .value("X-MICROSOFT-CDO-ALLDAYEVENT")
        .is_some_and(|v| v.eq_ignore_ascii_case("TRUE"));
    if busy.eq_ignore_ascii_case("FREE") || all_day {
        return Ok(());
    }
    let dtstart = ev
        .get("DTSTART")
        .ok_or_else(|| SkipReason::BadDate("no DTSTART".into()))?;
    if dtstart.param("VALUE") == Some("DATE") || dtstart.value.len() == 8 {
        return Ok(());
    }
    let start = parse_prop(dtstart, local)?;
    let end = match ev.get("DTEND") {
        Some(p) => parse_prop(p, local)?,
        None => start,
    };
    let length = end - start;
    let uid = ev.value("UID").unwrap_or_default();

    // Each occurrence is (original start, actual start).
    let occurrences: Vec<(DateTime<Tz>, DateTime<Tz>)> = if let Some(rid) = ev.get("RECURRENCE-ID")
    {
        vec![(parse_prop(rid, local)?, start)]
    } else if let Some(rule) = ev.value("RRULE") {
        let mut skip = HashSet::new();
        for p in ev.all("EXDATE") {
            for value in p.value.split(',') {
                skip.insert(parse_time(value, p.param("TZID"), local)?.timestamp());
            }
        }
        recur(rule, start, day.start - length, day.end)?
            .into_iter()
            .filter(|s| {
                !skip.contains(&s.timestamp())
                    && !overridden.contains(&(uid.to_owned(), s.timestamp()))
            })
            .map(|s| (s, s))
            .collect()
    } else {
        vec![(start, start)]
    };

    for (original, start) in occurrences {
        let end = start + length;
        if start >= day.end || end <= day.start {
            continue;
        }
        if let Some(zone) = unknown_zone(dtstart) {
            return Err(SkipReason::UnknownTimeZone(zone.to_owned()));
        }
        out.push(Meeting {
            id: format!(
                "{uid}/{}",
                original.to_utc().to_rfc3339_opts(SecondsFormat::Secs, true)
            ),
            title: title(ev),
            start: start.with_timezone(&local),
            end: end.with_timezone(&local),
            tentative: busy.eq_ignore_ascii_case("TENTATIVE"),
            join: ev.text("LOCATION").as_deref().and_then(join_link),
        });
    }
    Ok(())
}

/// Expands `rule` in the zone of `start`, so a series keeps its wall-clock time across DST.
/// Returns the starts from `after` to `before`, both inclusive.
fn recur(
    rule: &str,
    start: DateTime<Tz>,
    after: DateTime<Tz>,
    before: DateTime<Tz>,
) -> Result<Vec<DateTime<Tz>>, SkipReason> {
    let zone = rrule::Tz::Tz(start.timezone());
    let bad = |e: rrule::RRuleError| SkipReason::BadRecurrence(e.to_string());
    let set = rule
        .parse::<RRule<Unvalidated>>()
        .map_err(bad)?
        .build(start.with_timezone(&zone))
        .map_err(bad)?;
    let dates = set
        .after(after.with_timezone(&zone))
        .before(before.with_timezone(&zone))
        .all(u16::MAX)
        .dates;
    Ok(dates
        .into_iter()
        .map(|d| d.with_timezone(&start.timezone()))
        .collect())
}

fn parse_prop(p: &Prop, local: Tz) -> Result<DateTime<Tz>, SkipReason> {
    parse_time(&p.value, p.param("TZID"), local)
}

/// Parses a DATE-TIME value. A trailing `Z` means UTC, a TZID names the zone, and neither means
/// floating local time. An unknown TZID reads as UTC so the caller can still place the event on a
/// day and report it.
fn parse_time(value: &str, tzid: Option<&str>, local: Tz) -> Result<DateTime<Tz>, SkipReason> {
    let (digits, utc) = match value.strip_suffix('Z') {
        Some(digits) => (digits, true),
        None => (value, false),
    };
    let bad = || SkipReason::BadDate(value.to_owned());
    let naive = NaiveDateTime::parse_from_str(digits, "%Y%m%dT%H%M%S").map_err(|_| bad())?;
    let zone = match (utc, tzid) {
        (true, _) => Tz::UTC,
        (false, Some(name)) => zone_named(name).unwrap_or(Tz::UTC),
        (false, None) => local,
    };
    Ok(resolve(zone, naive))
}

fn zone_named(name: &str) -> Option<Tz> {
    windows_zones::iana(name).unwrap_or(name).parse().ok()
}

fn unknown_zone(p: &Prop) -> Option<&str> {
    let name = p.param("TZID")?;
    (!p.value.ends_with('Z') && zone_named(name).is_none()).then_some(name)
}

/// Places a wall-clock time in `zone`. An ambiguous time takes the earlier instant, and a time in
/// a DST gap moves forward an hour.
fn resolve(zone: Tz, naive: NaiveDateTime) -> DateTime<Tz> {
    zone.from_local_datetime(&naive)
        .earliest()
        .or_else(|| {
            zone.from_local_datetime(&(naive + TimeDelta::hours(1)))
                .earliest()
        })
        .expect("a wall-clock time exists within an hour of any instant")
}

fn title(ev: &Event) -> String {
    ev.text("SUMMARY")
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "(no title)".into())
}

/// The first `https://` URL in an unescaped location. The URL ends at whitespace or one of
/// `;,<>"'`, and loses a trailing `.` or `)`.
fn join_link(location: &str) -> Option<Url> {
    location.match_indices("https://").find_map(|(i, _)| {
        let rest = &location[i..];
        let end = rest
            .find(|c: char| c.is_whitespace() || ";,<>\"'".contains(c))
            .unwrap_or(rest.len());
        Url::parse(rest[..end].trim_end_matches(['.', ')'])).ok()
    })
}

struct Prop {
    name: String,
    params: Vec<(String, String)>,
    value: String,
}

impl Prop {
    fn param(&self, key: &str) -> Option<&str> {
        self.params
            .iter()
            .find(|(k, _)| k == key)
            .map(|(_, v)| v.as_str())
    }
}

/// The top-level properties of one VEVENT. Nested components such as VALARM are left out.
struct Event(Vec<Prop>);

impl Event {
    fn get(&self, name: &str) -> Option<&Prop> {
        self.0.iter().find(|p| p.name == name)
    }

    fn all<'a>(&'a self, name: &'a str) -> impl Iterator<Item = &'a Prop> {
        self.0.iter().filter(move |p| p.name == name)
    }

    fn value(&self, name: &str) -> Option<&str> {
        self.get(name).map(|p| p.value.as_str())
    }

    fn text(&self, name: &str) -> Option<String> {
        self.value(name).map(unescape)
    }
}

fn events(text: &str) -> Vec<Event> {
    let mut events = Vec::new();
    let mut current: Option<Vec<Prop>> = None;
    let mut depth = 0;
    for line in unfold(text) {
        let prop = split_prop(&line);
        let Some(props) = current.as_mut() else {
            if prop.name == "BEGIN" && prop.value.eq_ignore_ascii_case("VEVENT") {
                current = Some(Vec::new());
                depth = 0;
            }
            continue;
        };
        match prop.name.as_str() {
            "BEGIN" => depth += 1,
            "END" if depth > 0 => depth -= 1,
            "END" => events.extend(current.take().map(Event)),
            _ if depth == 0 => props.push(prop),
            _ => {}
        }
    }
    events
}

/// Joins each line that starts with a space or tab onto the line before it.
fn unfold(text: &str) -> Vec<String> {
    let mut lines: Vec<String> = Vec::new();
    for raw in text.split('\n') {
        let line = raw.strip_suffix('\r').unwrap_or(raw);
        match (line.strip_prefix([' ', '\t']), lines.last_mut()) {
            (Some(rest), Some(last)) => last.push_str(rest),
            _ => lines.push(line.to_owned()),
        }
    }
    lines
}

/// Splits `NAME;KEY=VALUE;KEY="VALUE":value`, honoring quoted parameter values.
fn split_prop(line: &str) -> Prop {
    let mut quoted = false;
    let colon = line
        .char_indices()
        .find(|&(_, c)| {
            if c == '"' {
                quoted = !quoted;
            }
            c == ':' && !quoted
        })
        .map(|(i, _)| i);
    let (head, value) = match colon {
        Some(i) => (&line[..i], &line[i + 1..]),
        None => (line, ""),
    };
    let mut parts = split_unquoted(head, ';').into_iter();
    let name = parts.next().unwrap_or_default().to_ascii_uppercase();
    let params = parts
        .filter_map(|part| part.split_once('='))
        .map(|(k, v)| (k.to_ascii_uppercase(), v.trim_matches('"').to_owned()))
        .collect();
    Prop {
        name,
        params,
        value: value.to_owned(),
    }
}

fn split_unquoted(s: &str, sep: char) -> Vec<&str> {
    let mut parts = Vec::new();
    let mut quoted = false;
    let mut from = 0;
    for (i, c) in s.char_indices() {
        if c == '"' {
            quoted = !quoted;
        } else if c == sep && !quoted {
            parts.push(&s[from..i]);
            from = i + 1;
        }
    }
    parts.push(&s[from..]);
    parts
}

/// Unescapes an ICS TEXT value: `\;`, `\,`, `\n`, and `\\`.
fn unescape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut chars = s.chars();
    while let Some(c) = chars.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        match chars.next() {
            Some('n' | 'N') => out.push('\n'),
            Some(other) => out.push(other),
            None => out.push('\\'),
        }
    }
    out
}
