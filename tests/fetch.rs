use std::io::{BufRead, BufReader, Write};
use std::net::TcpListener;
use std::thread;

use magenda::fetch::{FetchError, fetch};

/// Serves one HTTP response on a local port and returns the URL to fetch it from.
fn serve_once(status: &str, body: &'static str) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}/calendar.ics", listener.local_addr().unwrap());
    let status = status.to_owned();
    thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        let mut reader = BufReader::new(stream.try_clone().unwrap());
        let mut line = String::new();
        while reader.read_line(&mut line).unwrap() > 2 {
            line.clear();
        }
        let response = format!(
            "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        );
        stream.write_all(response.as_bytes()).unwrap();
    });
    url
}

#[test]
fn calendar_body_with_200_is_the_feed() {
    let body = "BEGIN:VCALENDAR\r\nEND:VCALENDAR\r\n";
    assert_eq!(fetch(&serve_once("200 OK", body)).unwrap(), body);
}

#[test]
fn non_200_status_means_the_link_is_broken() {
    let url = serve_once("404 Not Found", "gone");
    assert!(matches!(fetch(&url), Err(FetchError::Broken(_))));
}

#[test]
fn a_200_that_is_not_a_calendar_means_the_link_is_broken() {
    let url = serve_once("200 OK", "<html>Sign in</html>");
    assert!(matches!(fetch(&url), Err(FetchError::Broken(_))));
}

#[test]
fn refused_connection_means_offline() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}/calendar.ics", listener.local_addr().unwrap());
    drop(listener);
    assert!(matches!(fetch(&url), Err(FetchError::Offline(_))));
}
