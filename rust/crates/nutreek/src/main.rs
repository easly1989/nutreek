//! The walking skeleton (P04a). Configuration, all from the environment:
//!
//! - `NUTREEK_DB_PATH`: the SQLite file of the Go app; opened read only.
//! - `NUTREEK_USER_ID`: whose page to show. There is no sign-in: never expose the port.
//! - `NUTREEK_ADDR`: where to listen, 127.0.0.1:8080 by default; `:8080` is every interface.
#![forbid(unsafe_code)]

use std::{env, error::Error, path::Path};

use nutreek_domain::id::UserId;
use nutreek_store::Store;
use tokio::net::TcpListener;

fn var(name: &str) -> Result<String, String> {
    env::var(name).map_err(|e| format!("{name}: {e}"))
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn Error>> {
    let user_id = var("NUTREEK_USER_ID")?;
    let user_id = user_id
        .parse()
        .map_err(|e| format!("NUTREEK_USER_ID: {e}"))?;
    let user_id = UserId::new(user_id).ok_or("NUTREEK_USER_ID: not an id")?;
    let store = Store::open(Path::new(&var("NUTREEK_DB_PATH")?))?;
    let mut addr = env::var("NUTREEK_ADDR").unwrap_or_else(|_| "127.0.0.1:8080".to_owned());
    if addr.starts_with(':') {
        addr.insert_str(0, "0.0.0.0");
    }
    let listener = TcpListener::bind(&addr).await?;
    println!("listening on http://{}", listener.local_addr()?);
    axum::serve(listener, nutreek_web::router(store, user_id))
        .with_graceful_shutdown(async {
            // On an error there is no signal to wait for: keep serving.
            if tokio::signal::ctrl_c().await.is_err() {
                std::future::pending::<()>().await;
            }
        })
        .await?;
    Ok(())
}
