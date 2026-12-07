//! Turns a join link into the URL magenda launches, and launches it.

use std::io;
use std::process::{Command, Stdio};

use url::Url;

/// The feed has no link to a single event, so `o` and a meeting without a link open the day view.
pub const OUTLOOK_DAY: &str = "https://outlook.office.com/calendar/view/day";

/// A Zoom meeting link `/j/<digits>` becomes `zoommtg://zoom.us/join?confno=<digits>`, keeping
/// `pwd`. Every other link comes back unchanged.
pub fn launch_url(join: &Url) -> String {
    zoom_app_url(join).unwrap_or_else(|| join.to_string())
}

fn zoom_app_url(join: &Url) -> Option<String> {
    let host = join.host_str()?;
    if host != "zoom.us" && !host.ends_with(".zoom.us") {
        return None;
    }
    let segments: Vec<&str> = join.path_segments()?.filter(|s| !s.is_empty()).collect();
    let ["j", id] = segments[..] else {
        return None;
    };
    if !id.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let mut app = Url::parse("zoommtg://zoom.us/join").expect("valid URL");
    app.query_pairs_mut().append_pair("confno", id);
    if let Some((_, pwd)) = join.query_pairs().find(|(k, _)| k == "pwd") {
        app.query_pairs_mut().append_pair("pwd", &pwd);
    }
    Some(app.into())
}

/// Runs `setsid -f xdg-open <url>` and waits for `setsid` to return. `setsid` detaches the
/// launch, so closing magenda's terminal does not stop the browser from starting.
pub fn open(url: &str) -> io::Result<()> {
    let status = Command::new("setsid")
        .args(["-f", "xdg-open", url])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()?;
    if status.success() {
        Ok(())
    } else {
        Err(io::Error::other(format!("setsid xdg-open: {status}")))
    }
}
