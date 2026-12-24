//! bcrypt beside the async workers. Each run takes a core for a good part of a second: a flood of
//! sign-ins waits here, and the rest of the app goes on.

use std::sync::Arc;

use nutreek_domain::password::{self, NOBODY, NotAHash};
use tokio::sync::Semaphore;

use crate::session::random;

pub(crate) struct Passwords {
    turns: Arc<Semaphore>,
    /// For the test that every sign-in costs the same.
    #[cfg(test)]
    pub runs: std::sync::atomic::AtomicUsize,
}

impl Passwords {
    /// Half of the cores, at most 4.
    pub fn new() -> Self {
        let cores = std::thread::available_parallelism().map_or(1, usize::from);
        Self {
            turns: Arc::new(Semaphore::new((cores / 2).clamp(1, 4))),
            #[cfg(test)]
            runs: Default::default(),
        }
    }

    async fn run<T: Send + 'static>(&self, f: impl FnOnce() -> T + Send + 'static) -> T {
        #[cfg(test)]
        self.runs.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let turn = self.turns.clone().acquire_owned().await;
        // The turn ends with the work, also when nobody waits for the answer any more.
        let work = tokio::task::spawn_blocking(move || {
            let _turn = turn;
            f()
        });
        match work.await {
            Ok(out) => out,
            Err(e) => std::panic::resume_unwind(e.into_panic()),
        }
    }

    /// Without a hash, because nobody has the email, the answer is no after the same work (DV-02).
    pub async fn verify(&self, given: String, hash: Option<String>) -> Result<bool, NotAHash> {
        self.run(move || match hash {
            Some(hash) => password::verify(&given, &hash),
            None => password::verify(&given, NOBODY).map(|_| false),
        })
        .await
    }

    pub async fn hash(&self, given: String) -> String {
        let salt = random();
        self.run(move || password::hash(&given, salt)).await
    }
}
