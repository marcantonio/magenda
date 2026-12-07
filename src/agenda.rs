//! The time rules for the list: which meetings show, how each row reads, and where the cursor
//! starts. Pure functions of the meetings and the current time.

use chrono::{DateTime, TimeDelta};
use chrono_tz::Tz;
use url::Url;

#[derive(Clone, Debug, PartialEq)]
pub struct Meeting {
    /// UID plus the original start of the occurrence, so it survives a refresh.
    pub id: String,
    pub title: String,
    pub start: DateTime<Tz>,
    pub end: DateTime<Tz>,
    pub tentative: bool,
    /// `None` when the location holds no `https://` link.
    pub join: Option<Url>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RowState {
    InProgress,
    Soon,
    Upcoming,
}

/// How long before its start a meeting reads `soon`.
pub const SOON: TimeDelta = TimeDelta::minutes(5);

/// The state of a meeting that has not ended yet.
pub fn row_state(m: &Meeting, now: DateTime<Tz>) -> RowState {
    if m.start <= now {
        RowState::InProgress
    } else if m.start - now <= SOON {
        RowState::Soon
    } else {
        RowState::Upcoming
    }
}

/// The meetings that have not ended, in the order given, which is by start.
pub fn visible(ms: &[Meeting], now: DateTime<Tz>) -> Vec<&Meeting> {
    ms.iter().filter(|m| m.end > now).collect()
}

/// The meeting the user most likely wants to join. Among meetings in progress or starting soon,
/// prefer busy over tentative, then the latest start. With none of those, the next meeting.
pub fn default_cursor(visible: &[&Meeting], now: DateTime<Tz>) -> Option<String> {
    let latest = |busy_only: bool| {
        visible
            .iter()
            .filter(|m| row_state(m, now) != RowState::Upcoming)
            .filter(|m| !(busy_only && m.tentative))
            .reduce(|best, m| if m.start > best.start { m } else { best })
    };
    latest(true)
        .or_else(|| latest(false))
        .or(visible.first())
        .map(|m| m.id.clone())
}
