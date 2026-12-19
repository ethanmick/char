//! A local Codex thread is the durable session. Each submission attaches one
//! short-lived App Server and checks the signed-in account before starting work.
mod transport;

use char_api::{Capabilities, Failure, Input, Result, Session};
use char_core::{Archive, Harness, Output, Run};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    collections::VecDeque,
    path::PathBuf,
    time::{Duration, Instant},
};
use transport::Server;

pub const ID: &str = "local.codex#harness";
const FORMAT: &str = "codex/thread-v1";
pub struct Codex;

#[derive(Serialize, Deserialize)]
struct Binding {
    cwd: PathBuf,
    user: String,
    thread: String,
}

pub fn workspace(saved: &Archive) -> Option<PathBuf> {
    if saved.format != FORMAT {
        return None;
    }
    serde_json::from_slice::<Binding>(&saved.bytes)
        .ok()
        .map(|b| b.cwd)
}

fn invalid(field: &str) -> Failure {
    Failure::new(
        "codex.protocol",
        "Codex returned an unexpected response. Check your CLI version.",
        field,
    )
}

fn field<'a>(object: &'a Value, key: &'static str) -> Result<&'a str> {
    object[key]
        .as_str()
        .filter(|s| !s.is_empty())
        .ok_or_else(|| invalid(key))
}

fn account(result: &Value, binding: Option<&Binding>) -> Result<String> {
    if result["account"]["type"] != "chatgpt" || result["requiresOpenaiAuth"] != true {
        return Err(Failure::new(
            "codex.account.read",
            "Sign in with ChatGPT using codex login, then try again.",
            "account/read did not confirm ChatGPT authentication",
        ));
    }
    let user = field(result, "userId")?;
    if binding.is_some_and(|b| b.user != user) {
        return Err(Failure::new(
            "codex.account.changed",
            "Switch back to the original ChatGPT account or start a new session.",
            "account/read user ID does not match the saved thread",
        ));
    }
    Ok(user.to_owned())
}

impl Harness for Codex {
    fn id(&self) -> &'static str {
        ID
    }
    fn capabilities(&self) -> Capabilities {
        Capabilities {
            streaming: true,
            steering: true,
            cancellation: true,
            approvals: true,
            resume: true,
        }
    }

    fn prepare(
        &self,
        session: &Session,
        input: &Input,
        saved: Option<Archive>,
    ) -> Result<Box<dyn Run>> {
        let binding = match saved {
            None => None,
            Some(a) if a.format == FORMAT => Some(
                serde_json::from_slice::<Binding>(&a.bytes)
                    .map_err(|_| invalid("invalid Codex binding"))?,
            ),
            Some(_) => return Err(invalid("unknown Codex archive format")),
        };
        let cwd = session
            .workspace
            .clone()
            .map(Ok)
            .unwrap_or_else(std::env::current_dir)
            .map_err(|e| Failure::new("codex.cwd", "Reopen Char in the project directory.", e))?;
        if binding.as_ref().is_some_and(|b| b.cwd != cwd) {
            return Err(Failure::new(
                "codex.cwd.changed",
                "Reopen Char in this session’s original folder or use /new here.",
                format!(
                    "working directory differs from {}",
                    binding.as_ref().unwrap().cwd.display()
                ),
            ));
        }
        let server = Server::start(&cwd)?;
        Ok(Box::new(CodexRun {
            server,
            cwd,
            binding,
            user: String::new(),
            prompt: input.text().to_owned(),
            stage: Stage::New,
            since: Instant::now(),
            turn: None,
            approval: None,
            steering: VecDeque::new(),
            next_id: 10,
            pending_steers: 0,
            message: None,
            completed_items: Vec::new(),
            deferred: None,
        }))
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Stage {
    New,
    Initialize,
    Account,
    Attach,
    Bound,
    Starting,
    Active,
    Ended,
}

struct CodexRun {
    server: Server,
    cwd: PathBuf,
    binding: Option<Binding>,
    user: String,
    prompt: String,
    stage: Stage,
    since: Instant,
    turn: Option<String>,
    approval: Option<Value>,
    steering: VecDeque<String>,
    next_id: u64,
    pending_steers: usize,
    message: Option<String>,
    completed_items: Vec<Value>,
    deferred: Option<Output>,
}

impl CodexRun {
    fn request(&mut self, stage: Stage, id: u64, method: &str, params: Value) -> Result<()> {
        self.stage = stage;
        self.since = Instant::now();
        self.server
            .send(json!({"id":id,"method":method,"params":params}))
    }

    fn response(&mut self, packet: &Value) -> Result<Option<Output>> {
        let id = packet["id"]
            .as_u64()
            .ok_or_else(|| invalid("response id"))?;
        if let Some(error) = packet.get("error") {
            let (site, message) = match id {
                1 => (
                    "codex.initialize",
                    "Codex could not initialize. Check the installed CLI version.",
                ),
                2 => (
                    "codex.account.read",
                    "Couldn’t verify your ChatGPT sign-in. Run codex login and try again.",
                ),
                3 if self.binding.is_some() => (
                    "codex.resume",
                    "Codex couldn’t resume this thread. Close other writers or start a new session. Local history is still available.",
                ),
                3 => (
                    "codex.start",
                    "Codex couldn’t open the workspace. Check the project and Codex settings.",
                ),
                4 => (
                    "codex.turn.start",
                    "Codex rejected this request. Check the model and workspace settings.",
                ),
                _ => (
                    "codex.turn.steer",
                    "Codex couldn’t apply the correction. Check the result before sending it again.",
                ),
            };
            return Err(Failure::new(
                site,
                message,
                format!("App Server rejected request with code {}", error["code"]),
            ));
        }
        let result = &packet["result"];
        match (self.stage, id) {
            (Stage::Initialize, 1) => {
                self.server.send(json!({"method":"initialized"}))?;
                self.request(
                    Stage::Account,
                    2,
                    "account/read",
                    json!({"refreshToken":false}),
                )?;
            }
            (Stage::Account, 2) => {
                self.user = account(result, self.binding.as_ref())?;
                let mut params = json!({"cwd":self.cwd,"modelProvider":"openai","sandbox":"workspace-write",
                    "approvalPolicy":"on-request","approvalsReviewer":"user"});
                let method = if let Some(b) = &self.binding {
                    params["threadId"] = json!(b.thread);
                    params["excludeTurns"] = json!(true);
                    "thread/resume"
                } else {
                    "thread/start"
                };
                self.request(Stage::Attach, 3, method, params)?;
            }
            (Stage::Attach, 3) => {
                let thread = field(&result["thread"], "id")?;
                if self.binding.as_ref().is_some_and(|b| b.thread != thread)
                    || result["cwd"].as_str().map(std::path::Path::new) != Some(&self.cwd)
                    || result["modelProvider"] != "openai"
                    || !matches!(
                        result["sandbox"]["type"].as_str(),
                        Some("workspaceWrite" | "readOnly")
                    )
                    || result["approvalsReviewer"] != "user"
                    || result["approvalPolicy"] != "on-request"
                {
                    return Err(invalid(
                        "thread identity, model provider, sandbox or approval policy mismatch",
                    ));
                }
                let binding = Binding {
                    user: self.user.clone(),
                    thread: thread.into(),
                    cwd: self.cwd.clone(),
                };
                let bytes =
                    serde_json::to_vec(&binding).map_err(|_| invalid("encode thread binding"))?;
                self.binding = Some(binding);
                // The next poll can only happen after core has stored the thread ID.
                self.stage = Stage::Bound;
                return Ok(Some(Output::Checkpoint(Archive {
                    format: FORMAT.into(),
                    bytes,
                })));
            }
            (Stage::Starting, 4) => {
                self.turn = Some(field(&result["turn"], "id")?.to_owned());
                self.stage = Stage::Active;
                self.flush_steering()?;
            }
            (_, 10..) => self.pending_steers = self.pending_steers.saturating_sub(1),
            _ => return Err(invalid("out-of-order response")),
        }
        Ok(None)
    }

    fn flush_steering(&mut self) -> Result<()> {
        if let (Some(binding), Some(turn)) = (&self.binding, &self.turn) {
            while let Some(text) = self.steering.pop_front() {
                self.server
                    .send(json!({"method":"turn/steer","id":self.next_id,
                    "params":{"threadId":binding.thread,"expectedTurnId":turn,
                    "input":[{"type":"text","text":text}]}}))?;
                self.next_id += 1;
                self.pending_steers += 1;
            }
        }
        Ok(())
    }

    fn archive(&self) -> Result<Archive> {
        #[derive(Serialize)]
        struct Turn<'a> {
            #[serde(flatten)]
            binding: &'a Binding,
            turn: &'a str,
            items: &'a [Value],
        }
        let record = Turn {
            binding: self
                .binding
                .as_ref()
                .ok_or_else(|| invalid("missing thread"))?,
            turn: self
                .turn
                .as_deref()
                .ok_or_else(|| invalid("missing turn"))?,
            items: &self.completed_items,
        };
        Ok(Archive {
            format: FORMAT.into(),
            bytes: serde_json::to_vec(&record).map_err(|_| invalid("encode turn archive"))?,
        })
    }

    fn packet(&mut self, packet: Value) -> Result<Option<Output>> {
        let Some(method) = packet["method"].as_str() else {
            return self.response(&packet);
        };
        let p = &packet["params"];
        let ours = self
            .binding
            .as_ref()
            .is_some_and(|b| p["threadId"] == b.thread);
        if let Some(id) = packet.get("id") {
            if ours
                && self.turn.is_some()
                && self.turn.as_deref() == p["turnId"].as_str()
                && let Some(prompt) = approval_prompt(method, p)
            {
                self.approval = Some(id.clone());
                self.message = None;
                return Ok(Some(Output::Approval(prompt)));
            }
            // Unknown requests (including permission expansion) never receive consent.
            self.server.send(
                json!({"id":id,"error":{"code":-32601,"message":"Request unsupported by Char"}}),
            )?;
            return Ok(Some(Output::Tool(format!(
                "Declined unsupported request {method}"
            ))));
        }
        if !ours || self.turn.is_none() {
            return Ok(None);
        }
        let turn = self.turn.as_deref().unwrap();
        if let Some(other) = p["turnId"].as_str()
            && other != turn
        {
            return Ok(None);
        }
        let item = &p["item"];
        // Archive completed conversation and tool items separately from the
        // compact summaries the terminal displays. Never archive auth RPCs.
        if method == "item/completed"
            && matches!(
                item["type"].as_str(),
                Some(
                    "userMessage"
                        | "agentMessage"
                        | "commandExecution"
                        | "fileChange"
                        | "plan"
                        | "contextCompaction"
                )
            )
        {
            self.completed_items.push(item.clone());
        }
        let output = match method {
            "item/agentMessage/delta" => {
                let id = field(p, "itemId")?;
                let mut text = String::new();
                if self.message.as_ref().is_some_and(|prev| prev != id) {
                    text.push_str("\n\n")
                }
                self.message = Some(id.into());
                text.push_str(
                    p["delta"]
                        .as_str()
                        .ok_or_else(|| invalid("message delta"))?,
                );
                Output::Text(text)
            }
            "item/completed" if item["type"] == "agentMessage" => {
                let id = field(item, "id")?;
                if self.message.as_deref() == Some(id) {
                    return Ok(None);
                }
                self.message = Some(id.into());
                Output::Text(field(item, "text")?.to_owned())
            }
            "item/started" | "item/completed" => {
                let Some(summary) = tool(item, method == "item/completed") else {
                    return Ok(None);
                };
                self.message = None;
                Output::Tool(summary)
            }
            "turn/completed" if p["turn"]["id"] == turn => {
                self.stage = Stage::Ended;
                if self.pending_steers > 0 {
                    return Err(Failure::new(
                        "codex.steer.unconfirmed",
                        "The turn ended before Codex confirmed your correction. Check the result before resending.",
                        "turn/completed with an unanswered turn/steer",
                    ));
                }
                match p["turn"]["status"].as_str() {
                    Some("completed") => Output::Complete(Some(self.archive()?)),
                    Some("interrupted") => Output::Failed(Failure::new(
                        "codex.interrupted",
                        "Codex stopped before finishing. Check the result before continuing.",
                        "turn/completed status interrupted",
                    )),
                    _ => {
                        let info = &p["turn"]["error"]["codexErrorInfo"];
                        let category = info
                            .as_str()
                            .or_else(|| info.as_object()?.keys().next().map(String::as_str))
                            .unwrap_or("unknown");
                        Output::Failed(Failure::new(
                            "codex.turn.failed",
                            "Codex couldn’t finish. Check your connection and usage limits before retrying.",
                            format!("turn/completed status failed ({category})"),
                        ))
                    }
                }
            }
            _ => return Ok(None),
        };
        Ok(Some(output))
    }

    fn advance(&mut self) -> Result<Output> {
        if let Some(output) = self.deferred.take() {
            return Ok(output);
        }
        if self.approval.is_some() {
            self.server.check_alive()?;
            return Ok(Output::Pending);
        }
        match self.stage {
            Stage::New => self.request(
                Stage::Initialize,
                1,
                "initialize",
                json!({
                    "clientInfo":{"name":"char","title":"Char","version":env!("CARGO_PKG_VERSION")},
                    "capabilities":{"experimentalApi":false}
                }),
            )?,
            Stage::Bound => {
                let thread = &self.binding.as_ref().unwrap().thread;
                self.request(
                    Stage::Starting,
                    4,
                    "turn/start",
                    json!({"threadId":thread,"input":[{"type":"text","text":self.prompt}]}),
                )?;
            }
            Stage::Active => self.flush_steering()?,
            _ if self.since.elapsed() > Duration::from_secs(45) => {
                return Err(Failure::new(
                    "codex.timeout",
                    "Codex took too long to respond. Check the CLI and try again.",
                    "setup exceeded 45 seconds",
                ));
            }
            _ => {}
        }
        let mut text = String::new();
        for _ in 0..128 {
            let packet = match self.server.read() {
                Ok(Some(packet)) => packet,
                Ok(None) => break,
                // EOF can follow a final delta in this very poll. Persist the
                // partial reply before reporting the disconnected server.
                Err(e) if !text.is_empty() => {
                    self.deferred = Some(Output::Failed(e));
                    break;
                }
                Err(e) => return Err(e),
            };
            if let Some(output) = self.packet(packet)? {
                if let Output::Text(chunk) = output {
                    text.push_str(&chunk);
                } else if text.is_empty() {
                    return Ok(output);
                } else {
                    self.deferred = Some(output);
                    break;
                }
            }
        }
        Ok(if text.is_empty() {
            Output::Pending
        } else {
            Output::Text(text)
        })
    }
}

impl Run for CodexRun {
    fn poll(&mut self) -> Output {
        self.advance().unwrap_or_else(|e| match self.stage {
            Stage::New | Stage::Initialize | Stage::Account | Stage::Attach | Stage::Bound => {
                Output::Rejected(e)
            }
            _ => Output::Failed(e),
        })
    }
    fn accepts_steering(&self) -> bool {
        self.stage != Stage::Ended
    }
    fn decide(&mut self, allowed: bool) {
        if let Some(id) = self.approval.take() {
            let decision = if allowed { "accept" } else { "decline" };
            if let Err(e) = self
                .server
                .send(json!({"id":id,"result":{"decision":decision}}))
            {
                self.deferred = Some(Output::Failed(e));
            }
        }
    }
    fn steer(&mut self, text: &str) {
        self.steering.push_back(text.into())
    }
    fn cancel(&mut self) {
        if let (Some(thread), Some(turn)) = (&self.binding, &self.turn) {
            let _=self.server.send(json!({"id":5,"method":"turn/interrupt","params":{"threadId":thread.thread,"turnId":turn}}));
        }
        self.stage = Stage::Ended;
    }
}

impl Drop for CodexRun {
    fn drop(&mut self) {
        if self.stage == Stage::Active {
            self.cancel()
        }
    }
}

fn approval_prompt(method: &str, p: &Value) -> Option<String> {
    let reason = p["reason"].as_str().unwrap_or("");
    match method {
        "item/commandExecution/requestApproval" => {
            let command = p["command"].as_str()?;
            let folder = p["cwd"].as_str().unwrap_or("the project folder");
            Some(format!(
                "Allow this command once in {folder}?\n{command}\n{reason}"
            ))
        }
        "item/fileChange/requestApproval" if p["grantRoot"].is_null() && !reason.is_empty() => {
            Some(format!("Allow this file change once?\n{reason}"))
        }
        _ => None,
    }
}

fn tool(item: &Value, done: bool) -> Option<String> {
    let action = match item["type"].as_str()? {
        "commandExecution" => item["command"].as_str()?.to_owned(),
        "fileChange" => format!(
            "Edit {}",
            item["changes"]
                .as_array()?
                .iter()
                .filter_map(|v| v["path"].as_str())
                .collect::<Vec<_>>()
                .join(", ")
        ),
        "mcpToolCall" => format!("{} / {}", item["server"].as_str()?, item["tool"].as_str()?),
        "webSearch" => format!("Search {}", item["query"].as_str()?),
        _ => return None,
    };
    let status = if done {
        item["status"].as_str().unwrap_or("completed")
    } else {
        "running"
    };
    Some(format!(
        "{status} · {}",
        action.chars().take(500).collect::<String>()
    ))
}
