//! What keeps one client from taking the whole server: the memory for the bodies of the requests, the CPU for the checks of
//! the passwords, and the threads that answer everybody else
use std::collections::HashMap;
use std::io::{Read, Seek};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use anyhow::Context;
use axum::body::Body;
use bytes::Bytes;
use futures_util::StreamExt;
use http::header;
use tokio::io::AsyncWriteExt;
use tokio::sync::{OwnedSemaphorePermit, Semaphore};

use crate::error::{Error, Res};
use crate::py;
use crate::web::Resp;

/// Runs a long calculation. The other requests of this thread go to another one
pub fn heavy<T>(work: impl FnOnce() -> T) -> T {
    use tokio::runtime::{Handle, RuntimeFlavor};
    match Handle::try_current() {
        Ok(runtime) if runtime.runtime_flavor() == RuntimeFlavor::MultiThread => tokio::task::block_in_place(work),
        _ => work(),
    }
}

// Bodies ###

/// A bigger body waits in a temporary file
pub const SMALL_BODY: usize = 256 * 1024;
/// How much of the big bodies can be in memory at once: two uploads of the biggest size
const BODIES_KB: u32 = 200 * 1024;

pub struct Bodies(Arc<Semaphore>);

impl Default for Bodies {
    fn default() -> Self {
        Bodies(Arc::new(Semaphore::new(BODIES_KB as usize)))
    }
}

fn too_large<T>() -> Res<T> {
    refuse(413, "Can't read the request, it can be too large")
}

fn refuse<T>(status: u16, text: &str) -> Res<T> {
    Err(Error::Resp(Box::new(Resp::text(status, text))))
}

impl Bodies {
    /// Keep the permit while the body is in use. A slow client has no permit, so it does not stop the others
    pub async fn read(&self, body: Body, max: usize) -> Res<(Bytes, Option<OwnedSemaphorePermit>)> {
        let mut parts = body.into_data_stream();
        let mut small: Vec<u8> = vec![];
        let mut file = None;
        let mut size = 0;
        while let Some(part) = parts.next().await {
            let part = match part {
                Ok(part) => part,
                Err(e) => {
                    tracing::warn!("can't read the body of a request: {e}");
                    let is_limit = std::error::Error::source(&e).is_some_and(|e| e.to_string().contains("limit"));
                    return if is_limit { too_large() } else { refuse(400, "Can't read the request, it can be too large") };
                }
            };
            size += part.len();
            if size > max {
                return too_large();
            }
            if file.is_none() {
                if size <= SMALL_BODY {
                    small.extend_from_slice(&part);
                    continue;
                }
                let new = tempfile::tempfile().context("can't create a temporary file for the body of a request")?;
                let mut new = tokio::io::BufWriter::with_capacity(SMALL_BODY, tokio::fs::File::from_std(new));
                new.write_all(&std::mem::take(&mut small)).await?;
                file = Some(new);
            }
            if let Some(file) = &mut file {
                file.write_all(&part).await?;
            }
        }
        let Some(mut file) = file else { return Ok((small.into(), None)) };
        file.flush().await?;
        let mut file = file.into_inner().into_std().await;
        let kb = u32::try_from(size / 1024 + 1).unwrap_or(BODIES_KB).min(BODIES_KB);
        let permit = self.0.clone().acquire_many_owned(kb).await.map_err(anyhow::Error::new)?;
        let data = tokio::task::spawn_blocking(move || {
            let mut data = Vec::with_capacity(size);
            file.rewind()?;
            file.read_to_end(&mut data)?;
            std::io::Result::Ok(data)
        });
        Ok((data.await.map_err(anyhow::Error::new)??.into(), Some(permit)))
    }
}

/// Many clients see an answer only after they have sent the whole request
pub async fn skip(body: Body) {
    let mut parts = body.into_data_stream();
    while let Some(Ok(_)) = parts.next().await {}
}

// Logins ###

/// How many logins can wait for a check, or for the directory
const QUEUE: usize = 20;
const MAX_FAILED: u32 = 10;
const FAILED_PERIOD: Duration = Duration::from_secs(10 * 60);

/// The check of a password takes a lot of CPU by design, and anybody can ask for it
pub struct Logins {
    queue: Semaphore,
    checks: Arc<Semaphore>,
    /// The number of the wrong passwords since that time, by the name and the address of the client
    failed: Mutex<HashMap<(String, String), (u32, Instant)>>,
}

impl Default for Logins {
    fn default() -> Self {
        let cpus = std::thread::available_parallelism().map_or(1, usize::from);
        Logins { queue: Semaphore::new(QUEUE), checks: Arc::new(Semaphore::new((cpus / 2).clamp(1, 4))), failed: Mutex::default() }
    }
}

fn too_many<T>(text: &str, seconds: u64) -> Res<T> {
    let answer = Resp::text(429, text).with(header::RETRY_AFTER, &seconds.to_string());
    Err(Error::Resp(Box::new(answer)))
}

/// One login. Keep it until the end
pub struct Login<'a> {
    logins: &'a Logins,
    key: (String, String),
    _place: tokio::sync::SemaphorePermit<'a>,
}

impl Logins {
    pub fn begin(&self, name: &str, address: &str) -> Res<Login<'_>> {
        let key = (py::cut(name.trim(), 150).to_lowercase(), address.to_owned());
        self.check(&key)?;
        match self.queue.try_acquire() {
            Ok(place) => Ok(Login { logins: self, key, _place: place }),
            Err(_) => too_many("Too many users sign in now, try again in a few seconds", 5),
        }
    }
    fn check(&self, key: &(String, String)) -> Res<()> {
        let failed = self.failed.lock().unwrap_or_else(PoisonError::into_inner);
        match failed.get(key) {
            Some((count, since)) if *count >= MAX_FAILED && since.elapsed() < FAILED_PERIOD => {
                too_many("Too many wrong passwords, try again in 10 minutes", FAILED_PERIOD.saturating_sub(since.elapsed()).as_secs() + 1)
            }
            _ => Ok(()),
        }
    }
}

impl Login<'_> {
    /// Waits for the CPU. The permit must live until the end of the calculation, even if the client goes away
    pub async fn turn(&self) -> Res<OwnedSemaphorePermit> {
        let permit = self.logins.checks.clone().acquire_owned().await.map_err(anyhow::Error::new)?;
        self.logins.check(&self.key)?; // the ones before this one could fail
        Ok(permit)
    }
    pub fn end(self, is_right: bool) {
        let mut failed = self.logins.failed.lock().unwrap_or_else(PoisonError::into_inner);
        if is_right {
            failed.remove(&self.key);
            return;
        }
        // The checks are slow, so there can't be many names in one period
        failed.retain(|_, (_, since)| since.elapsed() < FAILED_PERIOD);
        failed.entry(self.key).or_insert((0, Instant::now())).0 += 1;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn status<T>(result: Res<T>) -> u16 {
        match result {
            Ok(_) => 200,
            Err(Error::Resp(r)) => r.status.as_u16(),
            Err(e) => panic!("{e}"),
        }
    }

    #[tokio::test]
    async fn bodies() {
        let bodies = Bodies::default();
        let free = || bodies.0.available_permits();
        let all = free();
        for (size, is_big) in [(0, false), (SMALL_BODY, false), (SMALL_BODY + 1, true), (3_000_000, true)] {
            let data: Vec<u8> = (0..size).map(|n| (n % 251) as u8).collect();
            let parts: Vec<_> = data.chunks(100_000).map(|c| std::io::Result::Ok(Bytes::copy_from_slice(c))).collect();
            let (read, permit) = bodies.read(Body::from_stream(futures_util::stream::iter(parts)), usize::MAX).await.unwrap();
            assert!(read == data, "{size}");
            assert_eq!((permit.is_some(), free() < all), (is_big, is_big), "{size}");
            drop(permit);
            assert_eq!(free(), all);
        }
        assert_eq!(status(bodies.read(Body::from(vec![0; 11]), 10).await), 413);
        assert_eq!(status(bodies.read(Body::from(vec![0; 10]), 10).await), 200);
        let broken = futures_util::stream::iter([Ok(Bytes::from("a")), Err(std::io::Error::other("gone"))]);
        assert_eq!(status(bodies.read(Body::from_stream(broken), 10).await), 400);
    }

    #[tokio::test]
    async fn wrong_passwords() {
        let logins = Logins::default();
        for _ in 0..MAX_FAILED {
            logins.begin("bob", "10.0.0.1").unwrap().end(false);
        }
        assert_eq!(status(logins.begin(" Bob ", "10.0.0.1")), 429);
        // Nobody can lock Bob out from another computer
        logins.begin("bob", "10.0.0.2").unwrap().end(true);
        logins.begin("alice", "10.0.0.1").unwrap().end(false);
        for _ in 0..2 {
            for _ in 1..MAX_FAILED {
                logins.begin("alice", "10.0.0.2").unwrap().end(false);
            }
            logins.begin("alice", "10.0.0.2").unwrap().end(true); // it begins from zero again
        }
        // The ones that already wait are refused too
        let waits = logins.begin("carol", "10.0.0.1").unwrap();
        for _ in 0..MAX_FAILED {
            logins.begin("carol", "10.0.0.1").unwrap().end(false);
        }
        assert_eq!(status(waits.turn().await), 429);
    }

    #[tokio::test]
    async fn queue_of_logins() {
        let logins = Logins::default();
        let mut waiting: Vec<_> = (0..QUEUE).map(|n| logins.begin(&n.to_string(), "").unwrap()).collect();
        assert_eq!(status(logins.begin("bob", "")), 429);
        waiting.pop();
        assert_eq!(status(logins.begin("bob", "")), 200);
    }
}
