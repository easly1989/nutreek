//! (d) HTTPS_PROXY. One test, alone in its process: it changes the environment.
#![allow(unsafe_code)]

mod common;

use std::time::Duration;

use common::{dns, serve};
use spike_outbound::egress::{Egress, Http};

async fn get(http: &Http, url: &str) -> Option<u16> {
    http.send(http::Request::get(url).body(vec![]).unwrap())
        .await
        .ok()
        .map(|a| a.status().as_u16())
}

#[tokio::test]
async fn only_the_operators_hosts_use_the_proxy() {
    let proxy = serve("127.0.0.1:0", None, |_| (418, String::new(), String::new())).await;
    let target = serve("127.0.0.1:0", None, |_| (200, String::new(), String::new())).await;
    for name in [
        "HTTP_PROXY",
        "http_proxy",
        "HTTPS_PROXY",
        "https_proxy",
        "ALL_PROXY",
        "all_proxy",
    ] {
        // SAFETY: the only test of this process, and nothing reads the environment meanwhile.
        unsafe { std::env::set_var(name, format!("http://{}", proxy.addr)) };
    }
    let limit = Duration::from_secs(5);
    let url = format!("http://target.test:{}/", target.addr.port());

    // Public-only: refused by the guard, and with the address allowed it goes there directly.
    let mut public = Egress::public(vec![]);
    dns(&mut public, &[&["127.0.0.1"]]);
    assert_eq!(get(&public.http(limit, 0).unwrap(), &url).await, None);
    public.blocked = |_| false;
    assert_eq!(get(&public.http(limit, 0).unwrap(), &url).await, Some(200));
    // https too: it reaches the target, which does not speak TLS.
    let secure = url.replace("http:", "https:");
    assert_eq!(get(&public.http(limit, 0).unwrap(), &secure).await, None);
    assert_eq!((proxy.hits(), target.hits()), (0, 2));

    // Set by the operator: through the proxy, as Go, https included (the mock refuses CONNECT).
    let operator = Egress::operator(vec![]).http(limit, 0).unwrap();
    assert_eq!(get(&operator, &url).await, Some(418));
    assert_eq!(get(&operator, "https://target.test/").await, None);
    assert_eq!((proxy.hits(), target.hits()), (2, 2));
    // Not as Go, which never sends a loopback host to the proxy (deviation in outbound.md).
    assert_eq!(
        get(&operator, &format!("http://{}/", target.addr)).await,
        Some(418)
    );
}
