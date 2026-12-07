use chrono::{DateTime, NaiveTime, TimeZone};
use chrono_tz::Tz;
use magenda::agenda::{Meeting, RowState, default_cursor, row_state, visible};

const NEW_YORK: Tz = chrono_tz::America::New_York;

/// A time on Thursday, Dec 3, 2026, in New York. `at("09:58")` or `at("09:54:59")`.
fn at(time: &str) -> DateTime<Tz> {
    let format = if time.len() == 5 { "%H:%M" } else { "%H:%M:%S" };
    let time = NaiveTime::parse_from_str(time, format).unwrap();
    let date = "2026-12-03".parse::<chrono::NaiveDate>().unwrap();
    NEW_YORK.from_local_datetime(&date.and_time(time)).unwrap()
}

fn meeting(id: &str, start: &str, end: &str, tentative: bool) -> Meeting {
    Meeting {
        id: id.into(),
        title: id.into(),
        start: at(start),
        end: at(end),
        tentative,
        join: None,
    }
}

fn cursor(meetings: &[Meeting], now: &str) -> Option<String> {
    default_cursor(&visible(meetings, at(now)), at(now))
}

#[test]
fn row_is_soon_from_five_minutes_before_start_and_in_progress_from_start() {
    let m = meeting("standup", "10:00", "10:20", false);
    assert_eq!(row_state(&m, at("09:54:59")), RowState::Upcoming);
    assert_eq!(row_state(&m, at("09:55")), RowState::Soon);
    assert_eq!(row_state(&m, at("09:59:59")), RowState::Soon);
    assert_eq!(row_state(&m, at("10:00")), RowState::InProgress);
    assert_eq!(row_state(&m, at("10:19:59")), RowState::InProgress);
}

#[test]
fn meeting_is_hidden_from_its_end() {
    let ms = [meeting("standup", "10:00", "10:20", false)];
    assert_eq!(visible(&ms, at("10:19:59")).len(), 1);
    assert!(visible(&ms, at("10:20")).is_empty());
}

#[test]
fn cursor_lands_on_the_busy_meeting_among_four_at_ten() {
    let ms = [
        meeting("tentative-1", "10:00", "11:00", true),
        meeting("tentative-2", "10:00", "10:30", true),
        meeting("busy", "10:00", "10:45", false),
        meeting("tentative-3", "10:00", "11:00", true),
    ];
    assert_eq!(cursor(&ms, "09:58").as_deref(), Some("busy"));
    assert_eq!(cursor(&ms, "10:10").as_deref(), Some("busy"));
}

#[test]
fn cursor_picks_the_latest_start_among_meetings_in_progress() {
    let ms = [
        meeting("long", "09:00", "11:00", false),
        meeting("later", "10:00", "10:30", false),
        meeting("upcoming", "10:30", "11:00", false),
    ];
    assert_eq!(cursor(&ms, "10:10").as_deref(), Some("later"));
}

#[test]
fn cursor_counts_a_meeting_starting_soon() {
    let ms = [
        meeting("running", "09:00", "10:00", false),
        meeting("standup", "10:00", "10:20", false),
    ];
    assert_eq!(cursor(&ms, "09:58").as_deref(), Some("standup"));
    assert_eq!(cursor(&ms, "09:50").as_deref(), Some("running"));
}

#[test]
fn cursor_prefers_busy_over_a_later_tentative_meeting() {
    let ms = [
        meeting("busy", "10:00", "11:00", false),
        meeting("tentative", "10:15", "11:00", true),
    ];
    assert_eq!(cursor(&ms, "10:20").as_deref(), Some("busy"));
}

#[test]
fn cursor_takes_a_tentative_meeting_when_no_busy_one_is_on() {
    let ms = [
        meeting("busy-later", "13:00", "14:00", false),
        meeting("tentative", "10:00", "11:00", true),
    ];
    assert_eq!(cursor(&ms, "10:20").as_deref(), Some("tentative"));
}

#[test]
fn cursor_falls_back_to_the_next_meeting() {
    let ms = [
        meeting("done", "08:00", "08:30", false),
        meeting("next", "11:00", "11:30", true),
        meeting("after", "12:00", "12:30", false),
    ];
    assert_eq!(cursor(&ms, "09:00").as_deref(), Some("next"));
}

#[test]
fn no_cursor_when_nothing_is_left() {
    let ms = [meeting("done", "08:00", "08:30", false)];
    assert_eq!(cursor(&ms, "09:00"), None);
    assert_eq!(cursor(&[], "09:00"), None);
}
