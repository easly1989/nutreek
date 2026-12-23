//! (d) The guard: address list, redirects, rebinding. The proxy has its own process: proxy.rs.

mod common;

use std::{net::IpAddr, time::Duration};

use common::{certificate, dns, serve};
use spike_outbound::egress::{Egress, Http, blocked_ip};

const LIMIT: Duration = Duration::from_secs(5);

async fn get(http: &Http, url: &str) -> Result<u16, String> {
    let request = http::Request::get(url).body(Vec::new()).unwrap();
    http.send(request)
        .await
        .map(|a| a.status().as_u16())
        .map_err(|e| e.to_string())
}

/// The table of internal/notify/client_test.go on `main`, and the edges of each range.
#[test]
fn addresses_as_go() {
    let refused = "127.0.0.1 ::1 10.0.0.5 192.168.1.10 172.16.0.1 169.254.169.254 100.64.0.1 0.0.0.0 \
        ::ffff:127.0.0.1 fe80::1 64:ff9b:1::1 2001::1 2002:a00:1::1 fec0::1 :: 64:ff9b::a00:1 \
        0.255.255.255 10.255.255.255 100.127.255.255 127.255.255.255 172.31.255.255 192.0.0.255 \
        198.18.0.0 198.19.255.255 224.0.0.1 239.255.255.255 240.0.0.1 255.255.255.255 ::7f00:1 \
        100::1 fc00::1 fdff::1 febf::1 feff::1 ff02::1 ::ffff:10.0.0.1";
    let allowed = "142.250.180.78 2a00:1450::5 1.0.0.0 9.255.255.255 11.0.0.0 100.63.255.255 100.128.0.0 \
        172.15.255.255 172.32.0.0 192.0.1.0 192.167.255.255 198.17.255.255 198.20.0.0 223.255.255.255 \
        64:ff9b:2::1 100:0:0:1::1 2001:1::1 2003::1 ::ffff:1.1.1.1";
    for (list, want) in [(refused, true), (allowed, false)] {
        for text in list.split_whitespace() {
            assert_eq!(blocked_ip(text.parse::<IpAddr>().unwrap()), want, "{text}");
        }
    }
    // Go strips the zone of an address; here a URL with one does not parse.
    assert!(reqwest::Url::parse("http://[::%25lo]/").is_err());
}

/// Every spelling of a loopback address, and a name with one bad address among good ones.
#[tokio::test]
async fn public_only_refuses() {
    let mock = serve("127.0.0.1:0", None, |_| (200, String::new(), String::new())).await;
    let port = mock.addr.port();
    let mut egress = Egress::public(vec![]);
    for host in [
        "127.0.0.1",
        "2130706433",
        "0x7f.1",
        "127.1",
        "[::1]",
        "[::ffff:127.0.0.1]",
        "localhost",
    ] {
        let error = get(
            &egress.http(LIMIT, 5).unwrap(),
            &format!("http://{host}:{port}/secret"),
        )
        .await
        .unwrap_err();
        assert!(
            error.contains("is not public") && !error.contains("secret"),
            "{host}: {error}"
        );
    }
    dns(&mut egress, &[&["93.184.215.14", "127.0.0.1"]]);
    let error = get(
        &egress.http(LIMIT, 5).unwrap(),
        &format!("http://mixed.test:{port}/"),
    )
    .await
    .unwrap_err();
    assert!(error.contains("127.0.0.1 is not public"), "{error}");
    assert_eq!(mock.hits(), 0);
}

/// The name is public when checked and private if asked again: it is asked once, and the
/// connection goes to the checked address. 127.0.0.2 plays the public address.
#[tokio::test]
async fn rebinding() {
    let good = serve("127.0.0.2:0", None, |r| {
        (200, String::new(), r.header("host").into())
    })
    .await;
    let port = good.addr.port();
    let inside = serve(&format!("127.0.0.1:{port}"), None, |_| {
        (200, String::new(), String::new())
    })
    .await;
    let mut egress = Egress::public(vec![]);
    egress.blocked = |ip| ip == IpAddr::from([127, 0, 0, 1]);
    let asked = dns(&mut egress, &[&["127.0.0.2"], &["127.0.0.1"]]);
    let http = egress.http(LIMIT, 5).unwrap();
    let url = format!("http://rebind.test:{port}/");
    let answer = http
        .send(http::Request::get(&url).body(vec![]).unwrap())
        .await
        .unwrap();
    assert_eq!(answer.body(), format!("rebind.test:{port}").as_bytes());
    assert_eq!(
        (asked.lock().unwrap().len(), good.hits(), inside.hits()),
        (1, 1, 0)
    );
    // The next connection asks again and checks again.
    assert!(
        get(&http, &url)
            .await
            .unwrap_err()
            .contains("is not public")
    );
    assert_eq!(inside.hits(), 0);
}

#[tokio::test]
async fn redirects() {
    let inside = serve("127.0.0.1:0", None, |_| (200, String::new(), String::new())).await;
    let port = inside.addr.port();
    let outside = serve("127.0.0.2:0", None, move |r| {
        let to = match r.line.as_str() {
            "GET /literal" => format!("http://127.0.0.1:{port}/"),
            "GET /name" => format!("http://inside.test:{port}/"),
            line => match line.trim_start_matches("GET /").parse::<u32>().unwrap() {
                0 => return (200, String::new(), String::new()),
                n => format!("/{}", n - 1),
            },
        };
        (302, format!("Location: {to}\r\n"), String::new())
    })
    .await;
    let mut egress = Egress::public(vec![]);
    egress.blocked = |ip| ip == IpAddr::from([127, 0, 0, 1]);
    dns(&mut egress, &[&["127.0.0.1"]]);
    let (import, push) = (
        egress.http(LIMIT, 5).unwrap(),
        egress.http(LIMIT, 0).unwrap(),
    );
    let base = format!("http://{}", outside.addr);
    for path in ["literal", "name"] {
        let error = get(&import, &format!("{base}/{path}")).await.unwrap_err();
        assert!(error.contains("is not public"), "{path}: {error}");
        assert_eq!(get(&push, &format!("{base}/{path}")).await, Ok(302));
    }
    assert_eq!(inside.hits(), 0);
    // Recipe import: four redirects pass, the fifth is refused.
    assert_eq!(get(&import, &format!("{base}/4")).await, Ok(200));
    assert!(
        get(&import, &format!("{base}/5"))
            .await
            .unwrap_err()
            .contains("too many redirects")
    );
}

/// TLS checks the name of the URL, not the address it was pinned to.
#[tokio::test]
async fn tls_uses_the_name() {
    let (root, acceptor) = certificate("good.test");
    let mock = serve("127.0.0.1:0", Some(acceptor), |_| {
        (200, String::new(), String::new())
    })
    .await;
    let port = mock.addr.port();
    let mut egress = Egress::operator(vec![root]);
    dns(&mut egress, &[&["127.0.0.1"]]);
    let http = egress.http(LIMIT, 0).unwrap();
    assert_eq!(
        get(&http, &format!("https://good.test:{port}/")).await,
        Ok(200)
    );
    assert!(
        get(&http, &format!("https://other.test:{port}/"))
            .await
            .unwrap_err()
            .contains("certificate")
    );
    egress = Egress::operator(vec![]);
    dns(&mut egress, &[&["127.0.0.1"]]);
    let error = get(
        &egress.http(LIMIT, 0).unwrap(),
        &format!("https://good.test:{port}/"),
    )
    .await
    .unwrap_err();
    assert!(error.contains("certificate"), "{error}");
}
