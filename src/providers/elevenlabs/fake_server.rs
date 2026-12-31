//! A server on this machine that plays the part of ElevenLabs.

use std::collections::HashMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

/// What the server does with a request.
#[derive(Debug, Clone)]
pub(crate) enum Reply {
    Answer {
        status: u16,
        headers: Vec<(&'static str, String)>,
        body: String,
    },
    /// Reads the request and says nothing.
    Silence,
    /// Reads the request and closes the connection.
    HangUp,
}

impl Reply {
    pub(crate) fn json(status: u16, body: impl Into<String>) -> Self {
        Self::Answer {
            status,
            headers: Vec::new(),
            body: body.into(),
        }
    }

    pub(crate) fn with(mut self, name: &'static str, value: impl Into<String>) -> Self {
        if let Self::Answer { headers, .. } = &mut self {
            headers.push((name, value.into()));
        }
        self
    }
}

#[derive(Debug, Clone)]
pub(crate) struct Request {
    pub(crate) line: String,
    /// Names in lower case.
    pub(crate) headers: HashMap<String, String>,
    pub(crate) body: Vec<u8>,
}

impl Request {
    /// The multipart fields, in order.
    pub(crate) fn fields(&self) -> Vec<(String, Vec<u8>)> {
        let kind = &self.headers["content-type"];
        let boundary = format!("--{}", kind.split("boundary=").nth(1).unwrap());
        split(&self.body, boundary.as_bytes())
            .into_iter()
            .filter_map(|part| {
                let end = find(part, b"\r\n\r\n")?;
                let head = String::from_utf8_lossy(&part[..end]).into_owned();
                let name = head.split("name=\"").nth(1)?.split('"').next()?.to_owned();
                let value = part[end + 4..].strip_suffix(b"\r\n")?.to_vec();
                Some((name, value))
            })
            .collect()
    }

    pub(crate) fn field(&self, name: &str) -> Option<Vec<u8>> {
        self.fields()
            .into_iter()
            .find_map(|(field, value)| (field == name).then_some(value))
    }

    pub(crate) fn text_field(&self, name: &str) -> Option<String> {
        self.field(name).map(|v| String::from_utf8(v).unwrap())
    }
}

pub(crate) struct Server {
    pub(crate) address: String,
    requests: Arc<Mutex<Vec<Request>>>,
    received: Receiver<()>,
    gone: Receiver<()>,
}

impl Server {
    /// Gives every request the same reply.
    pub(crate) fn start(reply: Reply) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = format!("http://{}", listener.local_addr().unwrap());
        let requests = Arc::new(Mutex::new(Vec::new()));
        let (received_sender, received) = channel();
        let (gone_sender, gone) = channel();
        let seen = Arc::clone(&requests);
        thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                let (reply, seen) = (reply.clone(), Arc::clone(&seen));
                let (received, gone) = (received_sender.clone(), gone_sender.clone());
                thread::spawn(move || serve(stream, &reply, &seen, &received, &gone));
            }
        });
        Self {
            address,
            requests,
            received,
            gone,
        }
    }

    pub(crate) fn requests(&self) -> Vec<Request> {
        self.requests.lock().unwrap().clone()
    }

    /// Waits until a whole request has arrived.
    pub(crate) async fn wait_for_request(&self) {
        wait(&self.received).await;
    }

    /// Waits until a client that got [`Reply::Silence`] closes the connection.
    pub(crate) async fn wait_for_hang_up(&self) {
        wait(&self.gone).await;
    }
}

/// Gives the client room to work, because it shares the thread with the test.
async fn wait(event: &Receiver<()>) {
    while event.try_recv().is_err() {
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
}

fn serve(
    stream: TcpStream,
    reply: &Reply,
    seen: &Mutex<Vec<Request>>,
    received: &Sender<()>,
    gone: &Sender<()>,
) {
    let mut reader = BufReader::new(stream.try_clone().unwrap());
    let Some(request) = read_request(&mut reader) else {
        return;
    };
    seen.lock().unwrap().push(request);
    let _ = received.send(());
    let mut stream = stream;
    match reply {
        Reply::Answer {
            status,
            headers,
            body,
        } => {
            let extra: String = headers
                .iter()
                .map(|(name, value)| format!("{name}: {value}\r\n"))
                .collect();
            let _ = write!(
                stream,
                "HTTP/1.1 {status} Fake\r\ncontent-type: application/json\r\n\
                 content-length: {}\r\nconnection: close\r\n{extra}\r\n{body}",
                body.len()
            );
        }
        Reply::Silence => {
            // Nothing else comes, so this returns when the client leaves.
            let _ = reader.read(&mut [0]);
            let _ = gone.send(());
        }
        Reply::HangUp => {}
    }
}

fn read_request(reader: &mut impl BufRead) -> Option<Request> {
    let line = read_line(reader)?;
    let mut headers = HashMap::new();
    loop {
        let header = read_line(reader)?;
        if header.is_empty() {
            break;
        }
        let (name, value) = header.split_once(':')?;
        headers.insert(name.to_lowercase(), value.trim().to_owned());
    }
    let mut body = Vec::new();
    if let Some(length) = headers.get("content-length") {
        body.resize(length.parse().ok()?, 0);
        reader.read_exact(&mut body).ok()?;
    } else if headers.contains_key("transfer-encoding") {
        loop {
            let size = usize::from_str_radix(&read_line(reader)?, 16).ok()?;
            let mut chunk = vec![0; size];
            reader.read_exact(&mut chunk).ok()?;
            read_line(reader)?;
            if size == 0 {
                break;
            }
            body.extend(chunk);
        }
    }
    Some(Request {
        line,
        headers,
        body,
    })
}

fn read_line(reader: &mut impl BufRead) -> Option<String> {
    let mut line = String::new();
    (reader.read_line(&mut line).ok()? > 0).then(|| line.trim_end().to_owned())
}

fn find(bytes: &[u8], wanted: &[u8]) -> Option<usize> {
    bytes.windows(wanted.len()).position(|w| w == wanted)
}

fn split<'a>(mut bytes: &'a [u8], separator: &[u8]) -> Vec<&'a [u8]> {
    let mut parts = Vec::new();
    while let Some(at) = find(bytes, separator) {
        parts.push(&bytes[..at]);
        bytes = &bytes[at + separator.len()..];
    }
    parts
}
