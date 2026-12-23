//! No reader of outside text panics, whatever it is given, and what they accept is sound.

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};

use jiff::civil::{Date, Weekday, date};
use nutreek_domain::address::blocked_ip;
use nutreek_domain::date::{self as dates, monday_of};
use nutreek_domain::format::Lang;
use nutreek_domain::number::{Quantity, decimal, non_negative};
use nutreek_domain::sealed::SecretBox;
use nutreek_domain::{i18n, off};
use proptest::prelude::*;

/// Any text, or one made of the pieces the readers look for.
fn text() -> impl Strategy<Value = String> {
    let pieces = "([0-9]{1,4}|[-+.,:;=_ TZ]|e|0x|inf|nan|m=|UTC|q=|it|en|[a-zA-Z]{2,9}|\\{\\{\\.|\\}\\}|[xX×g\"{}]|\\PC)";
    prop_oneof![
        any::<String>(),
        proptest::collection::vec(pieces, 0..12).prop_map(|p| p.concat()),
    ]
}

/// A value of a product of OpenFoodFacts, as JSON: a number, a number in a string, or neither.
fn off_value() -> impl Strategy<Value = String> {
    prop_oneof![
        4 => "-?(0|[1-9][0-9]{0,3})(\\.[0-9]{1,3})?([eE][-+]?[0-9]{1,3})?",
        4 => "\"-?[0-9]{0,4}[.,]?[0-9]{0,3}(e[0-9]{1,3})?\"",
        1 => "\"[-+]?(NaN|Inf|infinity|0x1p4|1_0)\"",
        1 => text().prop_map(|s| serde_json::Value::from(s).to_string()),
        1 => "null|true|\\[\\]|\\{\\}",
    ]
}

fn day() -> impl Strategy<Value = Date> {
    (-9999i16..=9999, 1i8..=12, 1i8..=28).prop_map(|(y, m, d)| date(y, m, d))
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 2000, failure_persistence: None, ..Default::default() })]

    #[test]
    fn readers_never_panic(s in text()) {
        if let Ok(v) = decimal(&s) {
            prop_assert!(v.is_finite());
        }
        if let Ok(v) = non_negative(&s) {
            prop_assert!(v >= 0.0);
        }
        if let Some(q) = Quantity::parse(&s) {
            prop_assert!(q.get() > 0.0 && q.get() <= 100_000.0);
        }
        if let Some(day) = dates::parse_day(&s) {
            prop_assert_eq!(day.to_string(), s.as_str());
        }
        dates::stored_day(&s);
        dates::stored_time(&s);
        dates::parse_clock(&s);
        Lang::parse(&s);
        Lang::from_accept_language(&s);
        i18n::fill_count(Lang::It, &s, 1, &[("Name", &s)]);
        off::unit_weight_g(&s);
        let sealer = SecretBox::new("a key of the tests").unwrap();
        prop_assert!(sealer.open(&s).is_err());
        prop_assert_eq!(sealer.open(&sealer.seal(&s, [7; 12]).unwrap()), Ok(s));
    }

    #[test]
    fn product_numbers_never_panic(
        typed in proptest::collection::vec(off_value(), 11),
        new in proptest::collection::vec((off_value(), "g|mg|µg|kcal|kJ|%|"), 5),
        per in "100g|100ml|serving|",
        size in "[0-9]{1,4}([.,][0-9])? ?(g|ml|G|oz)",
    ) {
        let names = ["energy-kcal", "energy", "proteins", "carbohydrates", "fat"];
        let mut nutriments = Vec::new();
        for (i, v) in typed.iter().take(10).enumerate() {
            let suffix = if i < 5 { "_100g" } else { "" };
            nutriments.push(format!("\"{}{suffix}\":{v}", names[i % 5]));
        }
        let nutrients = names.iter().zip(&new);
        let nutrients = nutrients.map(|(n, (v, unit))| format!("\"{n}\":{{\"value\":{v},\"unit\":\"{unit}\"}}"));
        let nutrients = nutrients.collect::<Vec<_>>().join(",");
        let product = format!(
            r#"{{"nutriments":{{{}}},"nutrition_data_per":"{per}","quantity":"{size}","serving_size":"{size}","serving_quantity":{},
            "nutrition":{{"aggregated_set":{{"per":"{per}","nutrients":{{{nutrients}}}}}}}}}"#,
            nutriments.join(","), typed[10],
        );
        let product: off::RawProduct = serde_json::from_str(&product).unwrap();
        let n = product.numbers();
        if n.complete {
            prop_assert!(n.kcal <= 900.0 && n.protein + n.carbs + n.fat <= 105.0);
        }
        prop_assert!(n.serving_g.is_none_or(|g| g > 0.0 && g <= 1000.0));
        prop_assert!(n.unit_weight_g.is_none_or(|g| g > 0.0));
    }

    #[test]
    fn formats_never_panic(v in any::<f64>(), n in any::<i64>(), day in day()) {
        for lang in Lang::ALL {
            lang.num(v);
            lang.delta(v, 1);
            lang.money(n, "EUR");
            dates::day_label(lang, n);
            dates::short_date(lang, day);
            dates::weeks_range(lang, day, n);
        }
    }

    /// What the shortest form shows is read back, with a dot or with a comma.
    #[test]
    fn numbers_come_back(v in any::<f64>().prop_filter("finite", |v| v.is_finite())) {
        prop_assert_eq!(decimal(&v.to_string()), Ok(v));
        prop_assert_eq!(decimal(&v.to_string().replace('.', ",")), Ok(v));
    }

    #[test]
    fn a_week_starts_on_its_monday(day in day()) {
        let monday = monday_of(day);
        prop_assert!(monday <= day && (day - monday).get_days() < 7);
        prop_assert!(monday.weekday() == Weekday::Monday || monday == Date::MIN);
        prop_assert_eq!(monday_of(monday), monday);
    }

    /// IPv4 inside IPv6 answers as the IPv4 address, or is refused with its whole range.
    #[test]
    fn hidden_ipv4_is_found(ip in any::<u32>()) {
        let ip = Ipv4Addr::from(ip);
        let blocked = blocked_ip(IpAddr::V4(ip));
        prop_assert_eq!(blocked_ip(IpAddr::V6(ip.to_ipv6_mapped())), blocked);
        let [a, b] = [(ip.to_bits() >> 16) as u16, ip.to_bits() as u16];
        for v6 in [
            Ipv6Addr::new(0, 0, 0, 0, 0, 0, a, b),
            Ipv6Addr::new(0x64, 0xff9b, 0, 0, 0, 0, a, b),
            Ipv6Addr::new(0x2002, a, b, 0, 0, 0, 0, 1),
        ] {
            prop_assert!(blocked_ip(IpAddr::V6(v6)));
        }
    }
}
