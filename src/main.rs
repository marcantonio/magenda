use std::env;
use std::io::{self, stdout};
use std::process::ExitCode;
use std::sync::mpsc::{Receiver, Sender};
use std::time::{Duration, Instant};

use chrono::{DateTime, NaiveDate, NaiveDateTime, TimeDelta, TimeZone, Timelike, Utc};
use chrono_tz::Tz;
use crossterm::event::{self, DisableBracketedPaste, EnableBracketedPaste, Event};
use crossterm::execute;
use magenda::app::{Action, App};
use magenda::fetch::{Request, Response};
use magenda::{feed, fetch, link, store, ui};
use ratatui::DefaultTerminal;

const USAGE: &str = "usage: magenda [--dump YYYY-MM-DD]";
/// The list redraws on each half minute, so a meeting's highlight starts on time.
const REDRAW_SECS: u32 = 30;
/// How often to check for a worker response while a request is out.
const RESPONSE_POLL: Duration = Duration::from_millis(50);

fn main() -> ExitCode {
    let args: Vec<String> = env::args().skip(1).collect();
    let local = local_zone();
    match args.as_slice() {
        [] => tui(local),
        [flag, date] if flag == "--dump" => match date.parse::<NaiveDate>() {
            Ok(date) => dump(date, local),
            Err(_) => usage(),
        },
        _ => usage(),
    }
}

fn usage() -> ExitCode {
    eprintln!("{USAGE}");
    ExitCode::FAILURE
}

/// The system zone, or UTC when it cannot be read.
fn local_zone() -> Tz {
    iana_time_zone::get_timezone()
        .ok()
        .and_then(|name| name.parse().ok())
        .unwrap_or(Tz::UTC)
}

fn tui(local: Tz) -> ExitCode {
    let clock = Clock::new(local);
    let cache = store::read_cache()
        .map(|(ics, written)| (ics, DateTime::<Utc>::from(written).with_timezone(&local)));
    // With a cache, skip the keyring lookup before the first frame. If the link is gone, the
    // first refresh reports it and the setup screen opens.
    let has_link = cache.is_some() || store::feed_url().is_some();
    let mut app = App::new(cache, has_link, clock.now());
    let (requests, responses) = fetch::spawn_worker();

    let mut terminal = ratatui::init();
    let restore_terminal = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let _ = execute!(stdout(), DisableBracketedPaste);
        restore_terminal(info);
    }));
    let _ = execute!(stdout(), EnableBracketedPaste);
    let result = run(&mut terminal, &mut app, &clock, &requests, &responses);
    let _ = execute!(stdout(), DisableBracketedPaste);
    ratatui::restore();

    match result {
        Ok(None) => ExitCode::SUCCESS,
        Ok(Some(url)) => match link::open(&url) {
            Ok(()) => ExitCode::SUCCESS,
            Err(e) => {
                eprintln!("Could not open the link: {e}");
                ExitCode::FAILURE
            }
        },
        Err(e) => {
            eprintln!("{e}");
            ExitCode::FAILURE
        }
    }
}

/// Runs until the user quits or picks a link to open, and returns that link.
fn run(
    terminal: &mut DefaultTerminal,
    app: &mut App,
    clock: &Clock,
    requests: &Sender<Request>,
    responses: &Receiver<Response>,
) -> io::Result<Option<String>> {
    // The first frame shows the cache. The first tick, right after it, starts the fetch.
    let mut next_tick = Instant::now();
    loop {
        terminal.draw(|f| ui::draw(f, app, clock.now()))?;
        let until_tick = next_tick.saturating_duration_since(Instant::now());
        let action = if until_tick.is_zero() {
            let now = clock.now();
            next_tick = Instant::now() + until_next_redraw(now);
            app.on_tick(now)
        } else if event::poll(if app.waiting() {
            until_tick.min(RESPONSE_POLL)
        } else {
            until_tick
        })? {
            match event::read()? {
                Event::Key(key) => app.on_key(key, clock.now()),
                Event::Paste(text) => {
                    app.on_paste(&text);
                    Action::None
                }
                _ => Action::None,
            }
        } else {
            Action::None
        };
        match action {
            Action::Quit => return Ok(None),
            Action::Open(url) => return Ok(Some(url)),
            Action::Request(request) => {
                let _ = requests.send(request);
            }
            Action::None => {}
        }
        while let Ok(response) = responses.try_recv() {
            app.on_response(response, clock.now());
        }
    }
}

fn until_next_redraw(now: DateTime<Tz>) -> Duration {
    let into = Duration::new(
        u64::from(now.second() % REDRAW_SECS),
        now.nanosecond() % 1_000_000_000,
    );
    Duration::from_secs(REDRAW_SECS.into()) - into
}

/// The wall clock in the local zone.
///
/// For testing only, `MAGENDA_NOW=YYYY-MM-DDTHH:MM[:SS]` starts the clock at that local time,
/// and it runs on from there.
struct Clock {
    local: Tz,
    offset: TimeDelta,
}

impl Clock {
    fn new(local: Tz) -> Clock {
        let start = env::var("MAGENDA_NOW")
            .ok()
            .and_then(|value| {
                NaiveDateTime::parse_from_str(&value, "%Y-%m-%dT%H:%M:%S")
                    .or_else(|_| NaiveDateTime::parse_from_str(&value, "%Y-%m-%dT%H:%M"))
                    .ok()
            })
            .and_then(|naive| local.from_local_datetime(&naive).earliest());
        Clock {
            local,
            offset: start.map_or(TimeDelta::zero(), |start| start.to_utc() - Utc::now()),
        }
    }

    fn now(&self) -> DateTime<Tz> {
        (Utc::now() + self.offset).with_timezone(&self.local)
    }
}

/// Prints one day's meetings so they can be checked against Outlook.
fn dump(date: NaiveDate, local: Tz) -> ExitCode {
    let ics = match fetch::refresh() {
        Ok(ics) => ics,
        Err(e) => {
            eprintln!("{e}. Using the cache.");
            match store::read_cache() {
                Some((ics, _)) => ics,
                None => {
                    eprintln!("There is no cache yet.");
                    return ExitCode::FAILURE;
                }
            }
        }
    };
    let parsed = feed::meetings_on(&ics, date, local);
    for m in &parsed.meetings {
        let launch = m.join.as_ref().map_or("-".into(), link::launch_url);
        let busy = if m.tentative { "tentative" } else { "busy" };
        println!(
            "{}-{}  {busy:<9}  {}  {launch}",
            m.start.format("%H:%M"),
            m.end.format("%H:%M"),
            m.title
        );
    }
    for s in &parsed.skipped {
        eprintln!("skipped {}: {}", s.title, s.reason);
    }
    ExitCode::SUCCESS
}
