use chrono::{DateTime, NaiveDateTime, TimeZone};
use chrono_tz::Tz;
use magenda::app::{App, Status};
use ratatui::Terminal;
use ratatui::backend::TestBackend;

const NEW_YORK: Tz = chrono_tz::America::New_York;

fn on(date_time: &str) -> DateTime<Tz> {
    let naive = NaiveDateTime::parse_from_str(date_time, "%Y-%m-%d %H:%M").unwrap();
    NEW_YORK.from_local_datetime(&naive).unwrap()
}

/// The top line of the list screen, with a feed written at `written` and the clock at `now`.
fn header(written: &str, now: &str, status: Status) -> String {
    let now = on(now);
    let feed = "BEGIN:VCALENDAR\r\nEND:VCALENDAR\r\n".to_string();
    let mut app = App::new(Some((feed, on(written))), true, now);
    app.status = status;
    let mut terminal = Terminal::new(TestBackend::new(60, 6)).unwrap();
    terminal.draw(|f| magenda::ui::draw(f, &app, now)).unwrap();
    let buffer = terminal.backend().buffer();
    let line: String = (0..buffer.area.width)
        .map(|x| buffer[(x, 0)].symbol())
        .collect();
    line.trim_end().to_string()
}

#[test]
fn a_feed_from_today_shows_only_its_time() {
    let line = header("2026-12-03 08:15", "2026-12-03 09:58", Status::Cached);
    assert!(line.ends_with("  as of 08:15"), "{line:?}");
}

#[test]
fn a_feed_from_an_earlier_day_shows_its_date() {
    let line = header("2026-12-02 23:02", "2026-12-03 09:58", Status::Cached);
    assert!(line.ends_with("  as of Wed Dec 2 23:02"), "{line:?}");
}

#[test]
fn offline_with_yesterdays_feed_shows_its_date() {
    let line = header("2026-12-02 23:02", "2026-12-03 09:58", Status::Offline);
    assert!(
        line.ends_with("  offline, as of Wed Dec 2 23:02"),
        "{line:?}"
    );
}
