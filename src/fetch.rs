//! Downloads the feed and runs the worker thread that owns network, cache, and keyring writes.

use std::fmt;
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread;
use std::time::Duration;

use crate::store;

#[derive(Clone, Debug, PartialEq)]
pub enum FetchError {
    /// No feed link is stored.
    NoLink,
    /// The request did not reach the server or did not finish.
    Offline(String),
    /// The server answered with something other than `200` and a calendar.
    Broken(String),
    /// The feed arrived but the keyring or the cache could not be written.
    Other(String),
}

impl fmt::Display for FetchError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            FetchError::NoLink => write!(f, "no feed link is saved"),
            FetchError::Offline(e) => write!(f, "offline: {e}"),
            FetchError::Broken(e) => write!(f, "the feed link stopped working: {e}"),
            FetchError::Other(e) => write!(f, "{e}"),
        }
    }
}

#[derive(Debug, PartialEq)]
pub enum Request {
    Refresh,
    Save(String),
    Remove,
}

#[derive(Debug, PartialEq)]
pub enum Response {
    Feed(Result<String, FetchError>),
    Saved(Result<String, FetchError>),
    Removed(Result<(), String>),
}

/// Downloads a feed. Only a `200` response whose body starts with `BEGIN:VCALENDAR` counts.
pub fn fetch(url: &str) -> Result<String, FetchError> {
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(20)))
        .http_status_as_error(false)
        .build()
        .into();
    let mut response = agent.get(url).call().map_err(classify)?;
    if response.status() != 200 {
        return Err(FetchError::Broken(format!("HTTP {}", response.status())));
    }
    let body = response.body_mut().read_to_vec().map_err(classify)?;
    let text = String::from_utf8_lossy(&body);
    let text = text.trim_start_matches('\u{feff}');
    if !text.starts_with("BEGIN:VCALENDAR") {
        return Err(FetchError::Broken("the response is not a calendar".into()));
    }
    Ok(text.to_owned())
}

fn classify(e: ureq::Error) -> FetchError {
    use ureq::Error::*;
    match e {
        Io(_)
        | Timeout(_)
        | HostNotFound
        | ConnectionFailed
        | Tls(_)
        | Rustls(_)
        | BodyStalled
        | ConnectProxyFailed(_)
        | Protocol(_) => FetchError::Offline(e.to_string()),
        _ => FetchError::Broken(e.to_string()),
    }
}

/// Fetches the stored link and writes the cache on success.
pub fn refresh() -> Result<String, FetchError> {
    let url = store::feed_url().ok_or(FetchError::NoLink)?;
    let text = fetch(&url)?;
    store::write_cache(&text)
        .map_err(|e| FetchError::Other(format!("cannot write the cache: {e}")))?;
    Ok(text)
}

/// Fetches a new link, and stores it and the feed only when the fetch succeeds.
fn save(url: &str) -> Result<String, FetchError> {
    let text = fetch(url)?;
    store::save_feed_url(url)
        .map_err(|e| FetchError::Other(format!("cannot save the link: {e}")))?;
    store::write_cache(&text)
        .map_err(|e| FetchError::Other(format!("cannot write the cache: {e}")))?;
    Ok(text)
}

/// Starts the thread that runs requests one at a time. It is the only writer of the cache and
/// the keyring. It stops when either channel closes.
pub fn spawn_worker() -> (Sender<Request>, Receiver<Response>) {
    let (requests, inbox) = mpsc::channel();
    let (outbox, responses) = mpsc::channel();
    thread::spawn(move || {
        for request in inbox {
            let response = match request {
                Request::Refresh => Response::Feed(refresh()),
                Request::Save(url) => Response::Saved(save(&url)),
                Request::Remove => {
                    Response::Removed(store::remove_feed_url().map_err(|e| e.to_string()))
                }
            };
            if outbox.send(response).is_err() {
                break;
            }
        }
    });
    (requests, responses)
}
