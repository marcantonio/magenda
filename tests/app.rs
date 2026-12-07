use chrono::{DateTime, NaiveDateTime, TimeZone};
use chrono_tz::Tz;
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use magenda::app::{Action, App, Screen, Status};
use magenda::fetch::{FetchError, Request, Response};
use magenda::link::OUTLOOK_DAY;

const NEW_YORK: Tz = chrono_tz::America::New_York;

/// A New York time on Thursday, Dec 3, 2026, such as `at("09:58")`.
fn at(time: &str) -> DateTime<Tz> {
    on("2026-12-03", time)
}

fn on(date: &str, time: &str) -> DateTime<Tz> {
    let naive = NaiveDateTime::parse_from_str(&format!("{date} {time}"), "%Y-%m-%d %H:%M:%S")
        .or_else(|_| NaiveDateTime::parse_from_str(&format!("{date} {time}"), "%Y-%m-%d %H:%M"))
        .unwrap();
    NEW_YORK.from_local_datetime(&naive).unwrap()
}

/// A VEVENT on Dec 3 whose title is its UID. Times are `HHMM` in New York.
fn event(uid: &str, start: &str, end: &str, busy: &str, location: &str) -> String {
    format!(
        "BEGIN:VEVENT\r\nUID:{uid}\r\nSUMMARY:{uid}\r\n\
         DTSTART;TZID=Eastern Standard Time:20261203T{start}00\r\n\
         DTEND;TZID=Eastern Standard Time:20261203T{end}00\r\n\
         X-MICROSOFT-CDO-BUSYSTATUS:{busy}\r\nLOCATION:{location}\r\nEND:VEVENT\r\n"
    )
}

fn calendar(events: &[String]) -> String {
    format!("BEGIN:VCALENDAR\r\n{}END:VCALENDAR\r\n", events.concat())
}

/// A morning: a standup and a tentative workshop at 10:00, a sync at 10:30, and a 1:1 with no link.
fn day() -> Vec<String> {
    vec![
        event(
            "standup",
            "1000",
            "1020",
            "BUSY",
            "https://example.zoom.us/j/1112223333?pwd=abc",
        ),
        event("workshop", "1000", "1100", "TENTATIVE", ""),
        event(
            "project-sync",
            "1030",
            "1100",
            "BUSY",
            "Room 1 [Google Meet]\\; https://meet.google.com/abc-defg-hij",
        ),
        event("one-on-one", "1300", "1330", "BUSY", ""),
    ]
}

fn app_at(time: &str) -> App {
    App::new(Some((calendar(&day()), at("09:50"))), true, at(time))
}

fn key(code: KeyCode) -> KeyEvent {
    KeyEvent::new(code, KeyModifiers::NONE)
}

fn char(c: char) -> KeyEvent {
    key(KeyCode::Char(c))
}

fn selected(app: &App) -> &str {
    app.meetings
        .iter()
        .find(|m| Some(&m.id) == app.cursor.as_ref())
        .map_or("", |m| m.title.as_str())
}

fn titles(app: &App) -> Vec<&str> {
    app.meetings.iter().map(|m| m.title.as_str()).collect()
}

fn setup_message(app: &App) -> &str {
    match &app.screen {
        Screen::Setup(setup) => setup.message.as_deref().unwrap_or(""),
        Screen::List => panic!("expected the setup screen"),
    }
}

#[test]
fn enter_on_a_meeting_with_a_link_opens_its_launch_url() {
    let mut app = app_at("09:58");
    assert_eq!(selected(&app), "standup");
    assert_eq!(
        app.on_key(key(KeyCode::Enter), at("09:58")),
        Action::Open("zoommtg://zoom.us/join?confno=1112223333&pwd=abc".into())
    );
}

#[test]
fn enter_on_a_meeting_without_a_link_and_o_open_outlook() {
    let mut app = app_at("09:58");
    for _ in 0..5 {
        app.on_key(char('j'), at("09:58"));
    }
    assert_eq!(selected(&app), "one-on-one");
    assert_eq!(
        app.on_key(key(KeyCode::Enter), at("09:58")),
        Action::Open(OUTLOOK_DAY.into())
    );
    assert_eq!(
        app.on_key(char('o'), at("09:58")),
        Action::Open(OUTLOOK_DAY.into())
    );
}

#[test]
fn arrows_and_jk_move_the_cursor_and_stop_at_the_ends() {
    // At 10:25 the standup has ended and the project sync starts soon.
    let now = at("10:25");
    let mut app = app_at("10:25");
    assert_eq!(selected(&app), "project-sync");
    let moves = [
        (char('k'), "workshop"),
        (key(KeyCode::Up), "workshop"),
        (char('j'), "project-sync"),
        (key(KeyCode::Down), "one-on-one"),
        (char('j'), "one-on-one"),
        (key(KeyCode::Up), "project-sync"),
    ];
    for (pressed, expected) in moves {
        assert_eq!(app.on_key(pressed, now), Action::None);
        assert_eq!(selected(&app), expected, "after {:?}", pressed.code);
    }
}

#[test]
fn q_esc_and_ctrl_c_quit() {
    let mut app = app_at("09:58");
    assert_eq!(app.on_key(char('q'), at("09:58")), Action::Quit);
    assert_eq!(app.on_key(key(KeyCode::Esc), at("09:58")), Action::Quit);
    let ctrl_c = KeyEvent::new(KeyCode::Char('c'), KeyModifiers::CONTROL);
    assert_eq!(app.on_key(ctrl_c, at("09:58")), Action::Quit);
}

#[test]
fn r_requests_one_refresh_at_a_time() {
    let mut app = app_at("09:58");
    assert_eq!(
        app.on_key(char('r'), at("09:58")),
        Action::Request(Request::Refresh)
    );
    assert_eq!(app.on_key(char('r'), at("09:58")), Action::None);
    app.on_response(Response::Feed(Ok(calendar(&day()))), at("09:58"));
    assert_eq!(
        app.on_key(char('r'), at("09:58")),
        Action::Request(Request::Refresh)
    );
}

#[test]
fn refresh_keeps_the_cursor_on_the_same_meeting_and_falls_back_when_it_is_gone() {
    let now = at("10:25");
    let mut app = app_at("10:25");
    app.on_key(key(KeyCode::Down), now);
    assert_eq!(selected(&app), "one-on-one");

    let mut changed = day();
    changed.push(event("all-hands", "1000", "1100", "BUSY", ""));
    app.on_response(Response::Feed(Ok(calendar(&changed))), now);
    assert!(titles(&app).contains(&"all-hands"));
    assert_eq!(selected(&app), "one-on-one");
    assert_eq!(app.status, Status::Live);
    assert_eq!(app.as_of, Some(now));

    changed.retain(|e| !e.contains("UID:one-on-one"));
    app.on_response(Response::Feed(Ok(calendar(&changed))), now);
    assert_eq!(selected(&app), "project-sync");
}

#[test]
fn failed_refreshes_keep_the_list_and_set_the_status() {
    let mut app = app_at("09:58");
    assert_eq!(app.status, Status::Cached);

    app.on_response(
        Response::Feed(Err(FetchError::Offline("".into()))),
        at("09:58"),
    );
    assert_eq!(app.status, Status::Offline);
    assert_eq!(titles(&app).len(), 4);

    app.on_response(
        Response::Feed(Err(FetchError::Broken("".into()))),
        at("09:58"),
    );
    assert_eq!(app.status, Status::LinkBroken);
    assert_eq!(titles(&app).len(), 4);

    let other = FetchError::Other("cannot write the cache".into());
    app.on_response(Response::Feed(Err(other)), at("09:58"));
    assert_eq!(app.error.as_deref(), Some("cannot write the cache"));
    assert_eq!(titles(&app).len(), 4);
}

#[test]
fn a_missing_link_opens_the_setup_screen() {
    let app = App::new(None, false, at("09:58"));
    assert!(matches!(app.screen, Screen::Setup(_)));
    assert_eq!(app.status, Status::NoLink);

    let mut app = app_at("09:58");
    app.on_response(Response::Feed(Err(FetchError::NoLink)), at("09:58"));
    assert!(matches!(app.screen, Screen::Setup(_)));
}

#[test]
fn setup_saves_a_pasted_link_and_reports_the_event_count() {
    let now = at("09:58");
    let mut app = App::new(None, false, now);
    app.on_paste("  https://example.test/calendar.ics\n");
    assert_eq!(
        app.on_key(key(KeyCode::Enter), now),
        Action::Request(Request::Save("https://example.test/calendar.ics".into()))
    );
    assert_eq!(app.on_key(key(KeyCode::Enter), now), Action::None);

    app.on_response(Response::Saved(Ok(calendar(&day()))), now);
    assert_eq!(setup_message(&app), "Found 4 events");
    assert_eq!(app.status, Status::Live);

    assert_eq!(app.on_key(key(KeyCode::Esc), now), Action::None);
    assert!(matches!(app.screen, Screen::List));
    assert_eq!(selected(&app), "standup");
}

#[test]
fn setup_shows_the_http_error_and_esc_quits_without_a_link() {
    let now = at("09:58");
    let mut app = App::new(None, false, now);
    app.on_paste("https://example.test/calendar.ics");
    app.on_key(key(KeyCode::Enter), now);
    let error = FetchError::Broken("HTTP 404 Not Found".into());
    app.on_response(Response::Saved(Err(error)), now);
    assert!(setup_message(&app).contains("HTTP 404"));
    assert_eq!(app.status, Status::NoLink);
    assert_eq!(app.on_key(key(KeyCode::Esc), now), Action::Quit);
}

#[test]
fn a_opens_setup_and_ctrl_d_removes_the_link() {
    let now = at("09:58");
    let mut app = app_at("09:58");
    app.on_key(char('a'), now);
    assert!(matches!(app.screen, Screen::Setup(_)));
    let ctrl_d = KeyEvent::new(KeyCode::Char('d'), KeyModifiers::CONTROL);
    assert_eq!(app.on_key(ctrl_d, now), Action::Request(Request::Remove));
    app.on_response(Response::Removed(Ok(())), now);
    assert_eq!(app.status, Status::NoLink);
    assert_eq!(setup_message(&app), "Link removed.");
}

#[test]
fn ticks_fetch_on_open_and_then_every_minute() {
    let mut app = app_at("09:58");
    assert_eq!(app.on_tick(at("09:58")), Action::Request(Request::Refresh));
    app.on_response(Response::Feed(Ok(calendar(&day()))), at("09:58:02"));
    assert_eq!(app.on_tick(at("09:58:30")), Action::None);
    assert_eq!(app.on_tick(at("09:59")), Action::Request(Request::Refresh));
}

#[test]
fn a_tick_after_midnight_shows_the_new_day() {
    let tomorrow = "BEGIN:VEVENT\r\nUID:friday\r\nSUMMARY:friday\r\n\
        DTSTART;TZID=Eastern Standard Time:20261204T090000\r\n\
        DTEND;TZID=Eastern Standard Time:20261204T093000\r\nEND:VEVENT\r\n";
    let mut events = day();
    events.push(tomorrow.into());
    let mut app = App::new(Some((calendar(&events), at("23:00"))), true, at("23:59"));
    assert!(!titles(&app).contains(&"friday"));

    app.on_tick(on("2026-12-04", "00:00:30"));
    assert_eq!(titles(&app), ["friday"]);
    assert_eq!(selected(&app), "friday");
}
