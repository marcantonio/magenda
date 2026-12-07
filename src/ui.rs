//! Draws the app with the terminal's own colors and only bold, dim, and reversed text, so the
//! window follows the terminal theme.

use chrono::DateTime;
use chrono_tz::Tz;
use ratatui::Frame;
use ratatui::layout::{Constraint, Layout, Margin, Rect};
use ratatui::style::{Modifier, Style, Stylize};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Cell, HighlightSpacing, Paragraph, Row, Table, TableState};

use crate::agenda::{self, Meeting, RowState};
use crate::app::{App, Screen, Setup, Status};

const LIST_KEYS: &str = "↑↓ move  enter join  o outlook  r refresh  a setup  q quit";

pub fn draw(f: &mut Frame, app: &App, now: DateTime<Tz>) {
    let area = f.area().inner(Margin::new(1, 0));
    match &app.screen {
        Screen::List => draw_list(f, area, app, now),
        Screen::Setup(setup) => draw_setup(f, area, app, setup),
    }
}

fn draw_list(f: &mut Frame, area: Rect, app: &App, now: DateTime<Tz>) {
    let broken = app.status == Status::LinkBroken;
    let note = footer_note(app);
    let [header, banner, body, note_area, keys] = Layout::vertical([
        Constraint::Length(1),
        Constraint::Length(u16::from(broken)),
        Constraint::Fill(1),
        Constraint::Length(u16::from(note.is_some())),
        Constraint::Length(1),
    ])
    .areas(area);

    f.render_widget(Line::from(now.format("%a %b %-d").to_string()), header);
    f.render_widget(Line::from(header_status(app, now)).right_aligned(), header);
    if broken {
        f.render_widget(
            Line::from("The feed link stopped working: press a").reversed(),
            banner,
        );
    }
    if let Some(note) = note {
        f.render_widget(Line::from(note), note_area);
    }
    f.render_widget(Line::from(LIST_KEYS).dim(), keys);

    let visible = agenda::visible(&app.meetings, now);
    if visible.is_empty() {
        let empty = match (app.as_of, app.status) {
            (None, Status::Cached) => "Loading the feed...",
            (None, _) => "There is no feed to show.",
            _ => "No more meetings today.",
        };
        f.render_widget(Line::from(empty), body);
        return;
    }
    let labels: Vec<String> = visible.iter().map(|m| labels(m, now)).collect();
    let label_width = labels.iter().map(String::len).max().unwrap_or(0);
    let rows = visible.iter().zip(&labels).map(|(m, label)| {
        let mut style = Style::new();
        if agenda::row_state(m, now) == RowState::InProgress {
            style = style.add_modifier(Modifier::REVERSED);
        }
        if m.tentative {
            style = style.add_modifier(Modifier::DIM);
        }
        let times = format!("{}-{}", m.start.format("%H:%M"), m.end.format("%H:%M"));
        Row::new([
            Cell::from(times),
            Cell::from(m.title.as_str()),
            Cell::from(Line::from(label.as_str()).right_aligned()),
        ])
        .style(style)
    });
    let widths = [
        Constraint::Length(11),
        Constraint::Fill(1),
        Constraint::Length(u16::try_from(label_width).unwrap_or(u16::MAX)),
    ];
    let table = Table::new(rows, widths)
        .column_spacing(2)
        .highlight_symbol("▌")
        .highlight_spacing(HighlightSpacing::Always)
        .row_highlight_style(Style::new().add_modifier(Modifier::BOLD));
    let selected = visible
        .iter()
        .position(|m| Some(&m.id) == app.cursor.as_ref());
    f.render_stateful_widget(table, body, &mut TableState::new().with_selected(selected));
}

fn header_status(app: &App, now: DateTime<Tz>) -> String {
    // A feed from an earlier day names its date, so yesterday's list never passes for today's.
    let as_of = app.as_of.map(|t| {
        let format = if t.date_naive() == now.date_naive() {
            "%H:%M"
        } else {
            "%a %b %-d %H:%M"
        };
        t.format(format).to_string()
    });
    match (app.status, as_of) {
        (Status::NoLink, _) => "no feed link: press a".into(),
        (Status::Offline, Some(t)) => format!("offline, as of {t}"),
        (Status::Offline, None) => "offline".into(),
        (_, Some(t)) => format!("as of {t}"),
        (_, None) => "loading...".into(),
    }
}

/// The footer line above the key hints: the last error, or else the skipped events.
fn footer_note(app: &App) -> Option<String> {
    if let Some(e) = &app.error {
        return Some(e.clone());
    }
    let first = app.skipped.first()?;
    let count = app.skipped.len();
    let events = if count == 1 { "event" } else { "events" };
    Some(format!(
        "Skipped {count} {events}. {}: {}",
        first.title, first.reason
    ))
}

fn labels(m: &Meeting, now: DateTime<Tz>) -> String {
    let mut labels = Vec::new();
    if agenda::row_state(m, now) == RowState::Soon {
        labels.push("soon");
    }
    if m.tentative {
        labels.push("tentative");
    }
    if m.join.is_none() {
        labels.push("no link");
    }
    labels.join("  ")
}

fn draw_setup(f: &mut Frame, area: Rect, app: &App, setup: &Setup) {
    let no_link = app.status == Status::NoLink;
    let [body, keys] = Layout::vertical([Constraint::Fill(1), Constraint::Length(1)]).areas(area);
    let length = setup.input.chars().count();
    let field = if length == 0 {
        Span::raw("paste the ICS link here").dim()
    } else {
        Span::raw(format!(
            "{} ({length} characters)",
            "•".repeat(length.min(40))
        ))
    };
    let lines = vec![
        Line::from("magenda setup").bold(),
        Line::from(""),
        Line::from("In Outlook on the web, open Settings, then Calendar, then Shared calendars."),
        Line::from("Publish your calendar at Can view titles and locations and copy the ICS link."),
        Line::from(""),
        Line::from(vec![Span::raw("ICS link  "), field]),
        Line::from(""),
        Line::from(setup.message.clone().unwrap_or_default()),
        Line::from(if no_link {
            "No link is saved."
        } else {
            "A link is saved."
        }),
    ];
    f.render_widget(Paragraph::new(lines), body);
    let esc = if no_link { "esc quit" } else { "esc back" };
    f.render_widget(
        Line::from(format!("enter save  ctrl+d remove  {esc}")).dim(),
        keys,
    );
}
