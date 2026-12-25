//! bcrypt beside the async workers. Each run takes a core for a good part of a second: a flood of
//! sign-ins waits here, and the rest of the app goes on.

use std::sync::Arc;
use std::time::Duration;

use nutreek_domain::password::{self, NOBODY, NotAHash};
use nutreek_store::Error;
use tokio::sync::{OwnedSemaphorePermit, Semaphore};
use tokio::time::timeout;

use crate::log::{Level, log};
use crate::session::random;

/// The longest wait for a turn; as long as for the database (DV-74).
const WAIT: Duration = Duration::from_secs(5);

/// Leave to use a core. It ends when it is dropped.
pub(crate) type Turn = OwnedSemaphorePermit;

pub(crate) struct Passwords {
    turns: Arc<Semaphore>,
    /// For the test that every sign-in costs the same.
    #[cfg(test)]
    pub runs: std::sync::atomic::AtomicUsize,
    /// How many asked for a turn.
    #[cfg(test)]
    pub asked: std::sync::atomic::AtomicUsize,
}

impl Passwords {
    /// Half of the cores, at most 4.
    pub fn new() -> Self {
        let cores = std::thread::available_parallelism().map_or(1, usize::from);
        Self {
            turns: Arc::new(Semaphore::new((cores / 2).clamp(1, 4))),
            #[cfg(test)]
            runs: Default::default(),
            #[cfg(test)]
            asked: Default::default(),
        }
    }

    /// Ask before anything is written for the password: [`Error::Busy`] refuses the request, and
    /// that must leave nothing behind.
    pub async fn turn(&self) -> Result<Turn, Error> {
        #[cfg(test)]
        self.asked
            .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let turn = timeout(WAIT, self.turns.clone().acquire_owned()).await;
        let turn = turn.map_err(|_| {
            log(Level::Warn, "too many passwords to check", &[]);
            Error::Busy
        })?;
        Ok(turn.expect("nobody closes the semaphore"))
    }

    async fn run<T: Send + 'static>(
        &self,
        turn: Turn,
        f: impl FnOnce() -> T + Send + 'static,
    ) -> T {
        #[cfg(test)]
        self.runs.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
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
    pub async fn verify(
        &self,
        turn: Turn,
        given: String,
        hash: Option<String>,
    ) -> Result<bool, NotAHash> {
        self.run(turn, move || match hash {
            Some(hash) => password::verify(&given, &hash),
            None => password::verify(&given, NOBODY).map(|_| false),
        })
        .await
    }

    pub async fn hash(&self, turn: Turn, given: String) -> String {
        let salt = random();
        self.run(turn, move || password::hash(&given, salt)).await
    }
}
