use magenda::link::launch_url;
use url::Url;

fn launch(link: &str) -> String {
    launch_url(&Url::parse(link).unwrap())
}

#[test]
fn zoom_meeting_link_opens_in_the_zoom_handler_with_its_password() {
    assert_eq!(
        launch("https://example.zoom.us/j/1234567890?pwd=AbC123.1&from=addon"),
        "zoommtg://zoom.us/join?confno=1234567890&pwd=AbC123.1"
    );
}

#[test]
fn zoom_meeting_link_without_password() {
    assert_eq!(
        launch("https://zoom.us/j/1234567890"),
        "zoommtg://zoom.us/join?confno=1234567890"
    );
}

#[test]
fn zoom_personal_room_stays_https() {
    assert_eq!(
        launch("https://example.zoom.us/my/someone?pwd=xyz"),
        "https://example.zoom.us/my/someone?pwd=xyz"
    );
}

#[test]
fn other_links_pass_through() {
    for link in [
        "https://meet.google.com/abc-defg-hij",
        "https://example.zoom.us/s/1234567890",
        "https://example.test/j/1234567890",
    ] {
        assert_eq!(launch(link), link);
    }
}
