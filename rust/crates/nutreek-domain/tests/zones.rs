//! `zone::instant` against Go's `time.Date` (oracle/zone makes and checks zones.json), with the zone
//! data that is inside the binary.

use std::collections::BTreeMap;

use jiff::{ToSpan, civil::Date, tz::TimeZoneDatabase};
use nutreek_domain::zone::instant;

#[test]
fn local_times_are_the_ones_of_go() {
    let recording: BTreeMap<String, BTreeMap<String, String>> =
        serde_json::from_str(include_str!("zones.json")).unwrap();
    let bundled = TimeZoneDatabase::bundled();
    let (mut wrong, mut by_jiff) = (Vec::new(), 0);
    for (name, days) in &recording {
        let zone = bundled.get(name).unwrap();
        for (day, offsets) in days {
            let midnight = day.parse::<Date>().unwrap().at(0, 0, 0, 0);
            let mut quarter = 0;
            for run in offsets.split(' ') {
                let (offset, times) = run.split_once('*').unwrap();
                let offset: i64 = offset.parse().unwrap();
                for _ in 0..times.parse().unwrap() {
                    let local = midnight + (15 * quarter).minutes();
                    let utc = jiff::tz::TimeZone::UTC.to_timestamp(local).unwrap();
                    let want = utc.as_second() - offset * 60;
                    let got = instant(local, &zone).unwrap().as_second();
                    if got != want {
                        wrong.push(format!("{name} {local}: {got}, Go {want}"));
                    }
                    by_jiff += i32::from(zone.to_timestamp(local).unwrap().as_second() != want);
                    quarter += 1;
                }
            }
            assert_eq!(quarter, 96, "{name} {day}");
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
    assert!(by_jiff > 0, "jiff alone would do: remove `zone::instant`");
    println!("jiff's own rule differs from Go on {by_jiff} quarters of an hour");
}
