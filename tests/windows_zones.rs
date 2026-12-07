use chrono_tz::Tz;
use magenda::windows_zones::{TABLE, iana};

/// Common Windows names with the zone CLDR's territory 001 row gives for each. Some defaults
/// are not the obvious city, such as Budapest for Central Europe.
const SAMPLES: [(&str, &str); 8] = [
    ("Pacific Standard Time", "America/Los_Angeles"),
    ("Eastern Standard Time", "America/New_York"),
    ("GMT Standard Time", "Europe/London"),
    ("W. Europe Standard Time", "Europe/Berlin"),
    ("Central Europe Standard Time", "Europe/Budapest"),
    ("India Standard Time", "Asia/Calcutta"),
    ("Tokyo Standard Time", "Asia/Tokyo"),
    ("AUS Eastern Standard Time", "Australia/Sydney"),
];

#[test]
fn common_zones_map_to_cldr_defaults_that_chrono_tz_parses() {
    for (windows, expected) in SAMPLES {
        assert_eq!(iana(windows), Some(expected), "{windows}");
        assert!(expected.parse::<Tz>().is_ok(), "{expected} does not parse");
    }
}

#[test]
fn every_mapped_zone_parses() {
    for (windows, zone) in TABLE {
        assert!(zone.parse::<Tz>().is_ok(), "{windows} maps to {zone}");
    }
}

#[test]
fn unknown_name_has_no_zone() {
    assert_eq!(iana("Customized Time Zone"), None);
    assert_eq!(iana("eastern standard time"), None);
}
