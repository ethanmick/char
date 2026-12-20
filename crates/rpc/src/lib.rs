//! Char application protocol v1. One JSON-RPC message per line, one outstanding
//! request per connection. The writer for a slow peer never runs on the owner.
use char_api::{client::*, *};
use char_client::{Client, Endpoint, offline, subscription, unexpected};
use serde::{Deserialize, Serialize};
use std::{
    io::{self, BufRead, BufReader, Read, Write},
    net::Shutdown,
    os::unix::net::UnixStream,
    sync::{Arc, Mutex, mpsc},
    thread,
    time::Duration,
};

const VERSION: u16 = 1;
const MAX: u64 = 8 * 1024 * 1024;
const TIMEOUT: Duration = Duration::from_secs(20);

#[derive(Serialize, Deserialize)]
struct Call {
    jsonrpc: String,
    id: u64,
    #[serde(flatten)]
    method: Method,
}
#[derive(Serialize, Deserialize)]
#[serde(tag = "method", content = "params")]
enum Method {
    #[serde(rename = "char.hello")]
    Hello { versions: Vec<u16> },
    #[serde(rename = "char.request")]
    Request(Request),
}
#[derive(Serialize, Deserialize)]
struct Frame {
    jsonrpc: String,
    #[serde(flatten)]
    body: Body,
}
#[derive(Serialize, Deserialize)]
#[serde(untagged)]
enum Body {
    Answer { id: u64, result: Answer },
    Failed { id: u64, error: Error },
    Event { method: String, params: Notice },
}
#[derive(Serialize, Deserialize)]
struct Error {
    code: i32,
    message: String,
    data: Failure,
}
#[derive(Serialize, Deserialize)]
enum Answer {
    Hello {
        version: u16,
        runtime: RuntimeId,
        capabilities: Vec<String>,
    },
    Reply(Box<Reply>),
}

fn read<T: serde::de::DeserializeOwned>(reader: &mut impl BufRead) -> Result<T> {
    let mut line = Vec::new();
    reader
        .take(MAX)
        .read_until(b'\n', &mut line)
        .map_err(offline)?;
    if line.last() != Some(&b'\n') {
        return Err(offline("truncated or oversized frame"));
    }
    serde_json::from_slice(&line).map_err(|_| unexpected())
}
fn write(writer: &mut impl Write, frame: impl Serialize) -> Result<()> {
    let mut data = serde_json::to_vec(&frame).map_err(|_| unexpected())?;
    if data.len() as u64 >= MAX {
        return Err(Failure::new(
            "rpc.size",
            "This request is too large. Send less text and try again.",
            "Send request failed because the frame exceeds 8 MiB",
        ));
    }
    data.push(b'\n');
    writer
        .write_all(&data)
        .and_then(|_| writer.flush())
        .map_err(offline)
}
fn send(out: &Mutex<UnixStream>, body: Body) -> Result<()> {
    let mut frame = Frame {
        jsonrpc: "2.0".into(),
        body,
    };
    loop {
        // write validates the whole frame before emitting any bytes. Keep the
        // newest contiguous suffix so the ordinary history cursor still works.
        let Err(error) = write(&mut *out.lock().unwrap(), &frame) else {
            return Ok(());
        };
        if error.site != "rpc.size" {
            return Err(error);
        }
        match &mut frame.body {
            Body::Answer {
                result: Answer::Reply(reply),
                ..
            } => {
                let (Reply::Open(Snapshot { page, .. }) | Reply::History(page)) = reply.as_mut()
                else {
                    return Err(error);
                };
                if page.items.len() <= 1 {
                    return Err(error);
                }
                page.items.drain(..page.items.len() / 2);
                page.older = true;
            }
            Body::Answer { .. } | Body::Failed { .. } => return Err(error),
            Body::Event { params, .. } => *params = Notice::Gap,
        }
    }
}
fn incompatible() -> Failure {
    Failure::new(
        "rpc.version",
        "Update Char on both machines to compatible versions.",
        "no common application protocol version",
    )
}
pub fn serve(socket: UnixStream, make: impl FnOnce() -> Result<Client>) -> Result<()> {
    // macOS can inherit O_NONBLOCK from the accept loop. A client may pause
    // arbitrarily between a successful handshake and the first request.
    socket.set_nonblocking(false).map_err(offline)?;
    let out = Arc::new(Mutex::new(socket.try_clone().map_err(offline)?));
    socket.set_write_timeout(Some(TIMEOUT)).map_err(offline)?;
    socket.set_read_timeout(Some(TIMEOUT)).map_err(offline)?;
    let mut reader = BufReader::new(socket);
    let hello: Call = read(&mut reader)?;
    let Method::Hello { versions } = hello.method else {
        return Err(unexpected());
    };
    if hello.jsonrpc != "2.0" || !versions.contains(&VERSION) {
        send(&out, failed(hello.id, incompatible()))?;
        return Ok(());
    }
    reader.get_ref().set_read_timeout(None).map_err(offline)?;
    let Client {
        runtime,
        endpoint,
        inbox,
    } = make()?;
    send(
        &out,
        Body::Answer {
            id: hello.id,
            result: Answer::Hello {
                version: VERSION,
                runtime,
                capabilities: vec![
                    "catalog".into(),
                    "observe".into(),
                    "commands".into(),
                    "folders".into(),
                    "start-worktree".into(),
                ],
            },
        },
    )?;
    let events = out.clone();
    thread::spawn(move || {
        loop {
            let params = match inbox.next_change(Duration::from_secs(60)) {
                Ok(Some(n)) => n,
                Ok(None) => continue,
                Err(e) if inbox.failure().is_some() => Notice::Stopped(e),
                Err(_) => break,
            };
            let last = matches!(params, Notice::Stopped(_));
            if send(
                &events,
                Body::Event {
                    method: "char.changed".into(),
                    params,
                },
            )
            .is_err()
                || last
            {
                break;
            }
        }
        let _ = events.lock().unwrap().shutdown(Shutdown::Both);
    });
    let mut selected = None;
    loop {
        let call: Call = read(&mut reader)?;
        if call.jsonrpc != "2.0" {
            return Err(unexpected());
        }
        let Method::Request(request) = call.method else {
            return Err(unexpected());
        };
        let operation = match &request {
            Request::Open(_) => "Open",
            Request::History(..) => "History",
            Request::ToolChunk(..) => "ToolChunk",
            Request::Catalog => "Catalog",
            Request::WatchViews { .. } => "WatchViews",
            Request::Browse(..) => "Browse",
            Request::Register(..) => "Register",
            Request::Create { .. } => "Create",
            Request::StartWorktree { .. } => "StartWorktree",
            Request::Command { .. } => "Command",
        };
        let body = match endpoint.call(request) {
            Ok(reply) => Body::Answer {
                id: call.id,
                result: Answer::Reply(Box::new(reply)),
            },
            Err(e) => failed(call.id, e),
        };
        let opened = match &body {
            Body::Answer {
                result: Answer::Reply(reply),
                ..
            } => match reply.as_ref() {
                Reply::Open(s) => Some(SessionRef {
                    runtime,
                    session: s.session.id,
                }),
                _ => None,
            },
            _ => None,
        };
        match send(&out, body) {
            Ok(()) => selected = opened.or(selected),
            Err(e) if e.site == "rpc.size" => {
                let message = match operation {
                    "Open" => {
                        "This chat is too large to load remotely. Open it on the host or choose another chat."
                    }
                    "History" => {
                        "An older message is too large to load remotely. Open the chat on the host to read it."
                    }
                    "Catalog" => {
                        "The session list is too large to load remotely. Open Char on the host."
                    }
                    _ => {
                        "The response is too large. Check the session on the host before retrying."
                    }
                };
                let error = Failure::new(
                    "rpc.size",
                    message,
                    format!("{operation} response exceeds 8 MiB"),
                );
                send(&out, failed(call.id, error))?;
                // Open selected a new stream on the worker. If its snapshot
                // couldn't cross the wire, restore the last visible stream.
                if opened.is_some()
                    && selected != opened
                    && let Some(old) = selected
                {
                    let _ = endpoint.call(Request::Open(old));
                    send(
                        &out,
                        Body::Event {
                            method: "char.changed".into(),
                            params: Notice::Gap,
                        },
                    )?;
                }
            }
            Err(e) => return Err(e),
        }
    }
}
fn failed(id: u64, data: Failure) -> Body {
    Body::Failed {
        id,
        error: Error {
            code: -32000,
            message: data.message.clone(),
            data,
        },
    }
}

struct Remote<W> {
    writer: Mutex<W>,
    answers: mpsc::Receiver<(u64, Result<Answer>)>,
    next: std::cell::Cell<u64>,
    folders: bool,
    start_worktree: bool,
}
impl<W: Write> Remote<W> {
    fn exchange(&self, method: Method) -> Result<Answer> {
        let id = self.next.get();
        self.next.set(id + 1);
        write(
            &mut *self.writer.lock().unwrap(),
            Call {
                jsonrpc: "2.0".into(),
                id,
                method,
            },
        )?;
        let (reply, result) = self.answers.recv_timeout(TIMEOUT).map_err(offline)?;
        if reply != id {
            return Err(offline("response out of order"));
        }
        result
    }
}
impl<W: Write + Send> Endpoint for Remote<W> {
    fn call(&self, request: Request) -> Result<Reply> {
        if !self.start_worktree && matches!(request, Request::StartWorktree { .. }) {
            return Err(Failure::new(
                "rpc.worktree.start",
                "Update the running Char runtime before starting a worktree from Ember.",
                "StartWorktree: owner lacks start-worktree capability",
            ));
        }
        if !self.folders && matches!(request, Request::Browse(..) | Request::Register(..)) {
            return Err(Failure::new(
                "rpc.folders",
                "Update Char on this host to choose another folder.",
                "missing folders capability",
            ));
        }
        match self.exchange(Method::Request(request))? {
            Answer::Reply(reply) => Ok(*reply),
            _ => Err(unexpected()),
        }
    }
}
pub fn connect(
    input: impl Read + Send + 'static,
    output: impl Write + Send + 'static,
    expected: Option<RuntimeId>,
) -> Result<Client> {
    let (updates, inbox) = subscription();
    let (tx, answers) = mpsc::sync_channel(1);
    thread::spawn(move || {
        let mut reader = BufReader::new(input);
        while let Ok(frame) = read::<Frame>(&mut reader) {
            if frame.jsonrpc != "2.0" {
                break;
            }
            let response = match frame.body {
                Body::Answer { id, result } => (id, Ok(result)),
                Body::Failed { id, error } => (id, Err(error.data)),
                Body::Event { method, params } if method == "char.changed" => {
                    updates.push(params);
                    continue;
                }
                _ => break,
            };
            if tx.try_send(response).is_err() {
                break;
            }
        }
    });
    let mut remote = Remote {
        folders: false,
        start_worktree: false,
        writer: Mutex::new(output),
        answers,
        next: std::cell::Cell::new(1),
    };
    let Answer::Hello {
        runtime,
        version,
        capabilities,
    } = remote.exchange(Method::Hello {
        versions: vec![VERSION],
    })?
    else {
        return Err(unexpected());
    };
    if version != VERSION
        || !["catalog", "observe", "commands"]
            .iter()
            .all(|c| capabilities.iter().any(|s| s == c))
    {
        return Err(incompatible());
    }
    remote.start_worktree = capabilities.iter().any(|c| c == "start-worktree");
    remote.folders = capabilities.iter().any(|c| c == "folders");
    if expected.is_some_and(|id| id != runtime) {
        return Err(Failure::new(
            "rpc.identity",
            "This host is serving a different profile. Check the connection before adding it again.",
            "runtime ID differs from saved identity",
        ));
    }
    Ok(Client {
        runtime,
        endpoint: Box::new(remote),
        inbox,
    })
}

// A cloned read handle must not keep the server connection alive after client drop.
struct Socket(UnixStream);
impl Write for Socket {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.0.write(buf)
    }
    fn flush(&mut self) -> io::Result<()> {
        self.0.flush()
    }
}
impl Drop for Socket {
    fn drop(&mut self) {
        let _ = self.0.shutdown(Shutdown::Both);
    }
}
pub fn local(stream: UnixStream, id: RuntimeId) -> Result<Client> {
    stream.set_write_timeout(Some(TIMEOUT)).map_err(offline)?;
    connect(
        stream.try_clone().map_err(offline)?,
        Socket(stream),
        Some(id),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn unsupported_version_cannot_open_a_subscription() {
        let (mut client, server) = UnixStream::pair().unwrap();
        let task = thread::spawn(move || serve(server, || panic!("incompatible client attached")));
        write(
            &mut client,
            Call {
                jsonrpc: "2.0".into(),
                id: 11,
                method: Method::Hello {
                    versions: vec![65535],
                },
            },
        )
        .unwrap();
        let frame: Frame = read(&mut BufReader::new(client)).unwrap();
        let Body::Failed { id, error } = frame.body else {
            panic!("expected error")
        };
        assert_eq!(id, 11);
        assert_eq!(error.data.site, "rpc.version");
        task.join().unwrap().unwrap();
    }
    #[test]
    fn oversized_notification_signals_a_gap() {
        let (reader, writer) = UnixStream::pair().unwrap();
        send(
            &Mutex::new(writer),
            Body::Event {
                method: "char.changed".into(),
                params: Notice::Delta {
                    session: 1,
                    revision: 2,
                    text: "a".repeat(MAX as usize),
                },
            },
        )
        .unwrap();
        let frame: Frame = read(&mut BufReader::new(reader)).unwrap();
        assert!(matches!(
            frame.body,
            Body::Event {
                params: Notice::Gap,
                ..
            }
        ));
    }

    #[test]
    fn streaming_notification_is_independent_of_history_size() {
        let mut bytes = vec![];
        write(
            &mut bytes,
            Frame {
                jsonrpc: "2.0".into(),
                body: Body::Event {
                    method: "char.changed".into(),
                    params: Notice::Delta {
                        session: 3,
                        revision: 4001,
                        text: "hello".into(),
                    },
                },
            },
        )
        .unwrap();
        assert!(bytes.len() < 140);
        assert_eq!(bytes.iter().filter(|b| **b == b'\n').count(), 1);
    }
}
