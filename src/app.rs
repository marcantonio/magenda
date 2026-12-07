//! UI state and its transitions. No I/O: key handlers return an `Action` that `main` performs.

use chrono::{DateTime, NaiveDate, TimeDelta};
use chrono_tz::Tz;
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

use crate::agenda::{self, Meeting};
use crate::feed::{self, Skipped};
use crate::fetch::{FetchError, Request, Response};
use crate::link;

/// How often the feed is fetched while the window is open.
pub const POLL: TimeDelta = TimeDelta::seconds(60);

pub struct App {
    pub screen: Screen,
    feed: Option<String>,
    /// When the shown feed was fetched. `None` until there is a feed.
    pub as_of: Option<DateTime<Tz>>,
    /// The meetings that overlap today, sorted by start.
    pub meetings: Vec<Meeting>,
    pub skipped: Vec<Skipped>,
    /// The id of the selected meeting.
    pub cursor: Option<String>,
    pub status: Status,
    /// The last error that has no place in the header, for the footer.
    pub error: Option<String>,
    in_flight: bool,
    last_fetch: Option<DateTime<Tz>>,
    day: NaiveDate,
}

pub enum Screen {
    List,
    Setup(Setup),
}

#[derive(Default)]
pub struct Setup {
    pub input: String,
    pub message: Option<String>,
    pub busy: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Status {
    /// Showing a feed fetched in this session.
    Live,
    /// Showing the cache, or nothing, until the first fetch returns.
    Cached,
    Offline,
    LinkBroken,
    NoLink,
}

#[derive(Debug, PartialEq)]
pub enum Action {
    None,
    Quit,
    Open(String),
    Request(Request),
}

impl App {
    /// `cache` is the cached feed and when it was written. Without a link, the setup screen opens.
    pub fn new(cache: Option<(String, DateTime<Tz>)>, has_link: bool, now: DateTime<Tz>) -> App {
        let (feed, as_of) = cache.map_or((None, None), |(ics, at)| (Some(ics), Some(at)));
        let mut app = App {
            screen: Screen::List,
            feed,
            as_of,
            meetings: Vec::new(),
            skipped: Vec::new(),
            cursor: None,
            status: Status::Cached,
            error: None,
            in_flight: false,
            last_fetch: None,
            day: now.date_naive(),
        };
        if !has_link {
            app.lose_link();
        }
        app.derive(now);
        app
    }

    /// True while a request is out, so `main` can poll for its response sooner.
    pub fn waiting(&self) -> bool {
        self.in_flight || matches!(&self.screen, Screen::Setup(setup) if setup.busy)
    }

    pub fn on_key(&mut self, key: KeyEvent, now: DateTime<Tz>) -> Action {
        if key.modifiers.contains(KeyModifiers::CONTROL) && key.code == KeyCode::Char('c') {
            return Action::Quit;
        }
        match self.screen {
            Screen::List => self.on_list_key(key.code, now),
            Screen::Setup(_) => self.on_setup_key(key),
        }
    }

    fn on_list_key(&mut self, code: KeyCode, now: DateTime<Tz>) -> Action {
        match code {
            KeyCode::Char('q') | KeyCode::Esc => Action::Quit,
            KeyCode::Up | KeyCode::Char('k') => self.move_cursor(-1, now),
            KeyCode::Down | KeyCode::Char('j') => self.move_cursor(1, now),
            KeyCode::Enter => Action::Open(
                self.selected()
                    .and_then(|m| m.join.as_ref())
                    .map_or_else(|| link::OUTLOOK_DAY.into(), link::launch_url),
            ),
            KeyCode::Char('o') => Action::Open(link::OUTLOOK_DAY.into()),
            KeyCode::Char('r') => self.refresh(now),
            KeyCode::Char('a') => {
                self.screen = Screen::Setup(Setup::default());
                Action::None
            }
            _ => Action::None,
        }
    }

    fn on_setup_key(&mut self, key: KeyEvent) -> Action {
        let no_link = self.status == Status::NoLink;
        let Screen::Setup(setup) = &mut self.screen else {
            return Action::None;
        };
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        match key.code {
            KeyCode::Esc if no_link => Action::Quit,
            KeyCode::Esc => {
                self.screen = Screen::List;
                Action::None
            }
            _ if setup.busy => Action::None,
            KeyCode::Enter if !setup.input.trim().is_empty() => {
                setup.busy = true;
                setup.message = Some("Checking the link...".into());
                Action::Request(Request::Save(setup.input.trim().to_owned()))
            }
            KeyCode::Char('d') if ctrl => {
                setup.busy = true;
                setup.message = Some("Removing the link...".into());
                Action::Request(Request::Remove)
            }
            KeyCode::Backspace => {
                setup.input.pop();
                Action::None
            }
            KeyCode::Char(c) if !ctrl => {
                setup.input.push(c);
                Action::None
            }
            _ => Action::None,
        }
    }

    /// A paste replaces the link field, so pasting again after a failed save starts over.
    pub fn on_paste(&mut self, text: &str) {
        if let Screen::Setup(setup) = &mut self.screen
            && !setup.busy
        {
            setup.input = text.trim().to_owned();
        }
    }

    pub fn on_response(&mut self, response: Response, now: DateTime<Tz>) {
        match response {
            Response::Feed(result) => {
                self.in_flight = false;
                self.apply(result, now);
            }
            Response::Saved(result) => {
                let message = match &result {
                    Ok(ics) => format!("Found {} events", feed::event_count(ics)),
                    Err(e) => e.to_string(),
                };
                self.finish_setup(message);
                if result.is_ok() {
                    self.apply(result, now);
                }
            }
            Response::Removed(Ok(())) => {
                self.status = Status::NoLink;
                self.finish_setup("Link removed.".into());
            }
            Response::Removed(Err(e)) => self.finish_setup(e),
        }
    }

    /// Re-reads today's meetings after midnight, keeps the cursor on a visible meeting, and
    /// fetches when `POLL` has passed since the last fetch started.
    pub fn on_tick(&mut self, now: DateTime<Tz>) -> Action {
        if now.date_naive() != self.day {
            self.derive(now);
        } else {
            self.sync_cursor(now);
        }
        // A clock that moved back, as after a manual change, also counts as due.
        let due = self
            .last_fetch
            .is_none_or(|last| now - last >= POLL || now < last);
        if due { self.refresh(now) } else { Action::None }
    }

    fn refresh(&mut self, now: DateTime<Tz>) -> Action {
        if self.in_flight || self.status == Status::NoLink {
            return Action::None;
        }
        self.in_flight = true;
        self.last_fetch = Some(now);
        Action::Request(Request::Refresh)
    }

    fn apply(&mut self, result: Result<String, FetchError>, now: DateTime<Tz>) {
        match result {
            Ok(ics) => {
                self.feed = Some(ics);
                self.as_of = Some(now);
                self.status = Status::Live;
                self.error = None;
                self.derive(now);
            }
            Err(FetchError::NoLink) => self.lose_link(),
            Err(FetchError::Offline(_)) => self.status = Status::Offline,
            Err(FetchError::Broken(_)) => self.status = Status::LinkBroken,
            Err(FetchError::Other(e)) => self.error = Some(e),
        }
    }

    fn lose_link(&mut self) {
        self.status = Status::NoLink;
        if matches!(self.screen, Screen::List) {
            self.screen = Screen::Setup(Setup::default());
        }
    }

    fn finish_setup(&mut self, message: String) {
        if let Screen::Setup(setup) = &mut self.screen {
            setup.busy = false;
            setup.input.clear();
            setup.message = Some(message);
        }
    }

    fn derive(&mut self, now: DateTime<Tz>) {
        self.day = now.date_naive();
        let parsed = self
            .feed
            .as_deref()
            .map(|ics| feed::meetings_on(ics, self.day, now.timezone()))
            .unwrap_or_default();
        self.meetings = parsed.meetings;
        self.skipped = parsed.skipped;
        self.sync_cursor(now);
    }

    /// Keeps the cursor on the same meeting id while it is visible, and otherwise moves it to
    /// the default meeting.
    fn sync_cursor(&mut self, now: DateTime<Tz>) {
        let visible = agenda::visible(&self.meetings, now);
        if !visible.iter().any(|m| Some(&m.id) == self.cursor.as_ref()) {
            self.cursor = agenda::default_cursor(&visible, now);
        }
    }

    fn move_cursor(&mut self, step: isize, now: DateTime<Tz>) -> Action {
        let visible = agenda::visible(&self.meetings, now);
        let at = visible
            .iter()
            .position(|m| Some(&m.id) == self.cursor.as_ref())
            .map_or(0, |i| i.saturating_add_signed(step));
        if let Some(m) = visible.get(at.min(visible.len().saturating_sub(1))) {
            self.cursor = Some(m.id.clone());
        }
        Action::None
    }

    fn selected(&self) -> Option<&Meeting> {
        self.meetings
            .iter()
            .find(|m| Some(&m.id) == self.cursor.as_ref())
    }
}
