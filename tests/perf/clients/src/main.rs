//! `pt-clients SERVER:PORT`: many clients that are connected to PerfTracker at the same time. See `../README.md`.
//!
//! Each client has one connection. All of them do the same stage at the same moment, and a stage begins when all clients
//! have ended the one before. The suite writes to the standard input, one line for each thing, its parts have tabs between:
//!
//! ```text
//! TENANT PROJECT                             a client, before the first stage
//! NAME TIMEOUT_SECS SECS METHOD PATH [BODY]  a stage. {tenant}, {hex}, and {project} are of the client
//! ```
//!
//! A client repeats its request until SECS have passed since the start of the stage, 0 is one request. After an error it waits
//! for the next stage, so a client has one error at most.
//!
//! The answer to a stage is one line of JSON. An empty line or the end of the input disconnects all clients. The first errors
//! of each kind go to the standard error.

use std::collections::BTreeMap;
use std::io::{self, BufRead, Write};
use std::net::{SocketAddr, ToSocketAddrs};
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio::sync::{Barrier, mpsc, oneshot};

struct Stage {
    name: String,
    timeout: Duration,
    /// How long a client repeats the request
    repeat: Duration,
    method: String,
    path: String,
    body: String,
    /// All clients begin together
    start: Barrier,
}

struct Client {
    server: SocketAddr,
    tenant: u32,
    project: String,
    stream: Option<TcpStream>,
}

/// What one client has done in a stage
#[derive(Default)]
struct Done {
    /// Of each answer: how long the client has waited, and the time of the request alone. The first wait begins with the stage
    times: Vec<(Duration, Duration)>,
    error: Option<String>,
    /// From the start of the stage until the last answer
    end: Duration,
    is_open: bool,
}
type Order = (Arc<Stage>, oneshot::Sender<Done>);

/// Why there was no answer
fn lost(_: io::Error) -> String {
    "lost_connection".to_owned()
}

/// Reads one answer to its end, and returns its status. The connection is still good if the second value is true
async fn answer(stream: &mut TcpStream) -> io::Result<(u16, bool, Vec<u8>)> {
    let mut buf = Vec::with_capacity(2048);
    let head = loop {
        if let Some(at) = find(&buf, b"\r\n\r\n") {
            break at + 4;
        }
        more(stream, &mut buf).await?;
    };
    let text = String::from_utf8_lossy(&buf[..head]).to_ascii_lowercase();
    let status = text.split(' ').nth(1).and_then(|code| code.parse().ok()).unwrap_or(0);
    let field =
        |name: &str| text.lines().filter_map(|line| line.split_once(':')).find(|(key, _)| *key == name).map(|(_, value)| value.trim());
    if field("transfer-encoding") == Some("chunked") {
        // The server sends no trailers, so this is the last chunk
        while !buf.ends_with(b"0\r\n\r\n") {
            more(stream, &mut buf).await?;
        }
    } else {
        let length: usize = field("content-length").and_then(|value| value.parse().ok()).unwrap_or(0);
        while buf.len() < head + length {
            more(stream, &mut buf).await?;
        }
    }
    let is_open = field("connection") != Some("close");
    buf.drain(..head);
    Ok((status, is_open, buf))
}

async fn more(stream: &mut TcpStream, buf: &mut Vec<u8>) -> io::Result<()> {
    if stream.read_buf(buf).await? == 0 {
        return Err(io::ErrorKind::UnexpectedEof.into());
    }
    Ok(())
}

fn find(hay: &[u8], needle: &[u8]) -> Option<usize> {
    hay.windows(needle.len()).position(|window| window == needle)
}

impl Client {
    fn fill(&self, text: &str) -> String {
        text.replace("{tenant}", &self.tenant.to_string())
            .replace("{hex}", &format!("{:08x}", self.tenant))
            .replace("{project}", &self.project)
    }

    async fn request(&mut self, stage: &Stage) -> Result<Duration, String> {
        let body = self.fill(&stage.body);
        let request = format!(
            "{} {} HTTP/1.1\r\nhost: server\r\nauthorization: Bearer perf-tenant-{}\r\ncontent-type: application/json\r\ncontent-length: {}\r\n\r\n{body}",
            stage.method,
            self.fill(&stage.path),
            self.tenant,
            body.len()
        );
        // Without a connection it is the first stage, or an earlier one has counted the reason
        if self.stream.is_none() {
            let stream = TcpStream::connect(self.server).await.map_err(|_| "connect".to_owned())?;
            let _ = stream.set_nodelay(true);
            self.stream = Some(stream);
        }
        let Some(stream) = self.stream.as_mut() else { return Err("connect".to_owned()) };
        let begin = Instant::now();
        stream.write_all(request.as_bytes()).await.map_err(lost)?;
        let (status, is_open, body) = answer(stream).await.map_err(lost)?;
        if !is_open {
            self.stream = None;
        }
        if status == 200 {
            return Ok(begin.elapsed());
        }
        Err(format!("http_{status} {}", String::from_utf8_lossy(&body[..body.len().min(300)]).replace(['\r', '\n'], " ")))
    }

    async fn live(mut self, mut orders: mpsc::Receiver<Order>) {
        while let Some((stage, reply)) = orders.recv().await {
            stage.start.wait().await;
            let start = Instant::now();
            let mut done = Done::default();
            loop {
                let begin = Instant::now();
                let found = tokio::time::timeout(stage.timeout, self.request(&stage)).await.unwrap_or_else(|_| Err("timeout".to_owned()));
                match found {
                    Ok(request) => {
                        done.times.push((begin.elapsed(), request));
                        done.end = start.elapsed();
                    }
                    Err(error) => {
                        if !error.starts_with("http_") {
                            // An answer can still be on its way, so the connection is of no use any more
                            self.stream = None;
                        }
                        done.error = Some(error);
                        break;
                    }
                }
                if start.elapsed() >= stage.repeat {
                    break;
                }
            }
            done.is_open = self.stream.is_some();
            let _ = reply.send(done);
        }
    }
}

fn micros() -> u128 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |since| since.as_micros())
}

fn fail(message: &str) -> ! {
    eprintln!("ERROR {message}");
    std::process::exit(2);
}

/// One stage of all clients: its numbers as JSON
async fn run(stage: Stage, clients: &[mpsc::Sender<Order>]) -> String {
    let stage = Arc::new(stage);
    let mut replies = Vec::with_capacity(clients.len());
    for client in clients {
        let (sender, receiver) = oneshot::channel();
        if client.send((stage.clone(), sender)).await.is_err() {
            fail("a client has stopped");
        }
        replies.push(receiver);
    }
    stage.start.wait().await;
    let (begin, started) = (micros(), Instant::now());
    let (mut whole, mut request, mut errors, mut connected) = (vec![], vec![], BTreeMap::<String, usize>::new(), 0);
    let mut last = Duration::ZERO;
    for reply in replies {
        let Ok(done) = reply.await else { fail("a client has stopped") };
        connected += usize::from(done.is_open);
        last = last.max(done.end);
        for (all, one) in done.times {
            whole.push(all.as_micros());
            request.push(one.as_micros());
        }
        if let Some(text) = done.error {
            let kind = text.split(' ').next().unwrap_or_default().to_owned();
            let count = errors.entry(kind).or_default();
            *count += 1;
            if *count <= 3 {
                eprintln!("ERROR {}: {text}", stage.name);
            }
        }
    }
    let last = if whole.is_empty() { started.elapsed() } else { last }.as_micros();
    let errors: Vec<String> = errors.iter().map(|(kind, count)| format!("\"{kind}\":{count}")).collect();
    format!(
        "{{\"begin_us\":{begin},\"end_us\":{},\"connected\":{connected},\"errors\":{{{}}},\"whole_us\":{whole:?},\"request_us\":{request:?}}}",
        begin + last,
        errors.join(",")
    )
}

#[tokio::main]
async fn main() {
    let server = std::env::args().nth(1).unwrap_or_else(|| fail("usage: pt-clients SERVER:PORT"));
    let server =
        server.to_socket_addrs().ok().and_then(|mut found| found.next()).unwrap_or_else(|| fail(&format!("cannot resolve {server}")));
    let mut clients = vec![];
    // Nothing runs while it waits for a line, so it may block this thread
    for line in io::stdin().lock().lines() {
        let line = line.unwrap_or_default();
        let parts: Vec<&str> = line.split('\t').collect();
        match parts[..] {
            [tenant, project] => {
                let Ok(tenant) = tenant.parse() else { fail(&format!("not a tenant: {line}")) };
                let (sender, receiver) = mpsc::channel(1);
                tokio::spawn(Client { server, tenant, project: project.to_owned(), stream: None }.live(receiver));
                clients.push(sender);
            }
            [name, timeout, repeat, method, path, ref body @ ..] => {
                let Ok(timeout) = timeout.parse() else { fail(&format!("not a time: {line}")) };
                let Ok(repeat) = repeat.parse() else { fail(&format!("not a time: {line}")) };
                let stage = Stage {
                    name: name.to_owned(),
                    timeout: Duration::from_secs_f64(timeout),
                    repeat: Duration::from_secs_f64(repeat),
                    method: method.to_owned(),
                    path: path.to_owned(),
                    body: body.join("\t"),
                    start: Barrier::new(clients.len() + 1),
                };
                println!("{}", run(stage, &clients).await);
                let _ = io::stdout().flush();
            }
            _ => break,
        }
    }
}
