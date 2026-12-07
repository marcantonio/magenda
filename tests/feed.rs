use chrono_tz::Tz;
use magenda::feed::{Parsed, SkipReason, Skipped, event_count, meetings_on};

const NEW_YORK: Tz = chrono_tz::America::New_York;
const RECURRING: &str = include_str!("fixtures/recurring.ics");
const FILTERS: &str = include_str!("fixtures/filters.ics");
const ZONES: &str = include_str!("fixtures/zones.ics");
const TEXT: &str = include_str!("fixtures/text.ics");

fn on(ics: &str, date: &str) -> Parsed {
    meetings_on(ics, date.parse().unwrap(), NEW_YORK)
}

/// Each meeting as "HH:MM-HH:MM title" in the meeting's own zone.
fn rows(parsed: &Parsed) -> Vec<String> {
    parsed
        .meetings
        .iter()
        .map(|m| {
            format!(
                "{}-{} {}",
                m.start.format("%H:%M"),
                m.end.format("%H:%M"),
                m.title
            )
        })
        .collect()
}

fn titled<'a>(parsed: &'a Parsed, prefix: &str) -> Vec<&'a str> {
    parsed
        .meetings
        .iter()
        .map(|m| m.title.as_str())
        .filter(|t| t.starts_with(prefix))
        .collect()
}

fn titled_rows(parsed: &Parsed, prefix: &str) -> Vec<String> {
    rows(parsed)
        .into_iter()
        .filter(|r| r[12..].starts_with(prefix))
        .collect()
}

#[test]
fn weekly_series_from_daylight_time_stays_at_ten_in_december() {
    assert_eq!(rows(&on(RECURRING, "2026-10-01"))[0], "10:00-10:15 Standup");
    assert_eq!(
        rows(&on(RECURRING, "2026-12-03")),
        ["10:00-10:15 Standup", "11:00-11:30 Europe sync"]
    );
}

#[test]
fn series_in_another_zone_follows_that_zones_daylight_time() {
    // Europe leaves daylight time on Oct 25 and New York on Nov 1, so the 17:00 Berlin meeting
    // lands an hour later in New York for one week.
    let europe = |date| titled_rows(&on(RECURRING, date), "Europe sync");
    assert_eq!(europe("2026-10-22"), ["11:00-11:30 Europe sync"]);
    assert_eq!(europe("2026-10-29"), ["12:00-12:30 Europe sync"]);
    assert_eq!(europe("2026-12-03"), ["11:00-11:30 Europe sync"]);
}

#[test]
fn exdate_removes_occurrences() {
    for date in ["2026-11-19", "2026-11-26", "2026-12-24"] {
        assert!(titled(&on(RECURRING, date), "Standup").is_empty(), "{date}");
    }
    assert_eq!(titled(&on(RECURRING, "2026-11-12"), "Standup"), ["Standup"]);
}

#[test]
fn until_in_utc_includes_the_last_occurrence() {
    assert_eq!(titled(&on(RECURRING, "2026-12-31"), "Standup"), ["Standup"]);
    assert!(titled(&on(RECURRING, "2027-01-07"), "Standup").is_empty());
}

#[test]
fn override_moves_an_occurrence_out_of_one_day_and_into_another() {
    assert!(titled(&on(RECURRING, "2026-12-03"), "Design review").is_empty());

    let moved = on(RECURRING, "2026-12-04");
    assert_eq!(rows(&moved), ["15:00-16:00 Design review (moved)"]);
    assert_eq!(
        moved.meetings[0].id,
        "design-review@example.test/2026-12-03T19:00:00Z"
    );
}

#[test]
fn override_with_utc_recurrence_id_replaces_the_occurrence() {
    assert_eq!(
        titled(&on(RECURRING, "2026-12-10"), "Design review"),
        ["Design review: final"]
    );
}

#[test]
fn cancelled_override_removes_the_occurrence() {
    assert!(titled(&on(RECURRING, "2026-12-17"), "Design review").is_empty());
    assert_eq!(
        rows(&on(RECURRING, "2026-12-24")),
        ["11:00-11:30 Europe sync", "14:00-15:00 Design review"]
    );
}

#[test]
fn monthly_series_by_weekday() {
    assert_eq!(
        titled_rows(&on(RECURRING, "2026-12-08"), "Monthly"),
        ["13:00-14:00 Monthly review"]
    );
    assert!(titled(&on(RECURRING, "2026-12-01"), "Monthly").is_empty());
    assert!(titled(&on(RECURRING, "2026-12-15"), "Monthly").is_empty());

    assert_eq!(
        titled_rows(&on(RECURRING, "2026-12-25"), "Month-end"),
        ["15:00-15:30 Month-end retro"]
    );
    assert!(titled(&on(RECURRING, "2026-12-18"), "Month-end").is_empty());
}

#[test]
fn occurrence_id_is_uid_and_original_start_in_utc() {
    let day = on(RECURRING, "2026-12-03");
    assert_eq!(
        day.meetings[0].id,
        "standup@example.test/2026-12-03T15:00:00Z"
    );
}

#[test]
fn drops_free_and_all_day_events_and_keeps_overlap_with_the_day() {
    let day = on(FILTERS, "2026-12-03");
    assert_eq!(
        rows(&day),
        [
            "23:30-00:30 Overnight deploy",
            "09:00-09:30 Busy meeting",
            "11:00-12:00 Tentative meeting",
            "15:00-15:30 Plain event",
        ]
    );
    let tentative: Vec<bool> = day.meetings.iter().map(|m| m.tentative).collect();
    assert_eq!(tentative, [false, false, true, false]);
    assert!(day.skipped.is_empty());
}

#[test]
fn converts_every_zone_form_to_local_time() {
    let day = on(ZONES, "2026-12-03");
    assert_eq!(
        rows(&day),
        [
            "10:00-10:30 New York call",
            "11:00-11:30 Berlin call",
            "12:00-12:30 UTC call",
            "13:00-13:30 Pacific call",
            "14:00-14:30 Floating call",
            "15:00-15:30 London call",
        ]
    );
}

#[test]
fn converts_to_the_local_zone_it_is_given() {
    let berlin = chrono_tz::Europe::Berlin;
    let day = meetings_on(ZONES, "2026-12-03".parse().unwrap(), berlin);
    let new_york = day
        .meetings
        .iter()
        .find(|m| m.title == "New York call")
        .unwrap();
    assert_eq!(new_york.start.timezone(), berlin);
    assert_eq!(new_york.start.format("%H:%M").to_string(), "16:00");
}

#[test]
fn unknown_time_zone_is_skipped_on_its_day_only() {
    let expected = [Skipped {
        title: "Custom zone call".into(),
        reason: SkipReason::UnknownTimeZone("Customized Time Zone".into()),
    }];
    assert_eq!(on(ZONES, "2026-12-03").skipped, expected);
    assert!(on(ZONES, "2026-12-04").skipped.is_empty());
}

#[test]
fn unfolds_unescapes_and_finds_join_links() {
    let day = on(TEXT, "2026-12-03");
    let titles: Vec<&str> = day.meetings.iter().map(|m| m.title.as_str()).collect();
    assert_eq!(
        titles,
        [
            "A very long meeting title that Outlook folds across two lines",
            "Plan, review; decide \\ ship",
            "Parenthesized link",
            "(no title)",
        ]
    );
    let links: Vec<Option<&str>> = day
        .meetings
        .iter()
        .map(|m| m.join.as_ref().map(|u| u.as_str()))
        .collect();
    assert_eq!(
        links,
        [
            Some("https://meet.google.com/abc-defg-hij"),
            None,
            Some("https://example.zoom.us/j/7778889999?pwd=abc"),
            Some("https://example.test/room-2"),
        ]
    );
}

#[test]
fn counts_events() {
    assert_eq!(event_count(TEXT), 4);
    assert_eq!(event_count(RECURRING), 8);
}
