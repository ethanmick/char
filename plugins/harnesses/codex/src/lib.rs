//! A local Codex thread is the durable session. Each submission attaches one
//! short-lived App Server and checks the signed-in account before starting work.
mod transport;

use char_api::{
    Capabilities, Failure, Input, Result, Session, ToolAction, ToolActivity, ToolPhase,
};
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
#[derive(Default)]
pub struct Codex {
    pub instructions: Option<String>,
}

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
            approvals: false,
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
            instructions: self.instructions.clone(),
            prompt: input.text().to_owned(),
            stage: Stage::New,
            since: Instant::now(),
            turn: None,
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
    instructions: Option<String>,
    prompt: String,
    stage: Stage,
    since: Instant,
    turn: Option<String>,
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
                let mut params = json!({
                    "cwd": self.cwd,
                    "modelProvider": "openai",
                    "sandbox": "danger-full-access",
                    "approvalPolicy": "never",
                });
                if let Some(instructions) = &self.instructions {
                    params["developerInstructions"] = json!(instructions);
                }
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
                    || result["sandbox"]["type"] != "dangerFullAccess"
                    || result["approvalPolicy"] != "never"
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
            // Even an unexpected approval request must never pause the session.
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
                let first = self.message.as_deref() != Some(id);
                self.message = Some(id.into());
                let text = p["delta"]
                    .as_str()
                    .ok_or_else(|| invalid("message delta"))?
                    .to_owned();
                if first {
                    Output::Message(text)
                } else {
                    Output::Text(text)
                }
            }
            "item/completed" if item["type"] == "agentMessage" => {
                let id = field(item, "id")?;
                if self.message.as_deref() == Some(id) {
                    return Ok(None);
                }
                self.message = Some(id.into());
                Output::Message(field(item, "text")?.to_owned())
            }
            "item/started" | "item/completed" => {
                let Some(activity) = tool(item, method == "item/completed") else {
                    return Ok(None);
                };
                self.message = None;
                Output::Activity(Box::new(activity))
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
    fn decide(&mut self, _allowed: bool) {}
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

// Never collapse two calls by command text. Missing IDs stay unpaired in history.
fn tool(item: &Value, done: bool) -> Option<ToolActivity> {
    fn bounded(value: &str, count: usize) -> String {
        let mut chars = value.chars();
        let mut text: String = chars.by_ref().take(count).collect();
        if chars.next().is_some() {
            text.push('…');
        }
        text
    }
    let field = |key: &str| item[key].as_str().map(|s| bounded(s, 1024));
    let mut description = None;
    let mut input = None;
    let mut output = item["aggregatedOutput"]
        .as_str()
        .filter(|s| !s.is_empty())
        .map(str::to_owned);
    let actions = item["commandActions"]
        .as_array()
        .map(Vec::as_slice)
        .unwrap_or_default();
    if let [action] = actions {
        description = match action["type"].as_str() {
            Some("read") => action["name"].as_str().map(|s| format!("Read {s}")),
            Some("listFiles") => action["path"]
                .as_str()
                .map(|s| format!("List files in {s}")),
            Some("search") => action["query"].as_str().map(|s| format!("Search for {s}")),
            _ => None,
        };
    }
    let pretty = |v: &Value| serde_json::to_string_pretty(v).ok();
    let action = match item["type"].as_str()? {
        "commandExecution" => ToolAction::Command {
            command: item["command"].as_str()?.to_owned(),
            // Mixed commands are never classified as read-only.
            read: !actions.is_empty() && actions.iter().all(|a| a["type"] == "read"),
        },
        "fileChange" => {
            let changes = item["changes"].as_array()?;
            input = Some(
                changes
                    .iter()
                    .map(|v| {
                        format!(
                            "{}\n{}",
                            v["path"].as_str().unwrap_or_default(),
                            v["diff"].as_str().unwrap_or_default()
                        )
                    })
                    .collect::<Vec<_>>()
                    .join("\n"),
            );
            ToolAction::Edit {
                paths: changes
                    .iter()
                    .filter_map(|v| v["path"].as_str().map(str::to_owned))
                    .collect(),
            }
        }
        "mcpToolCall" => {
            description = item["appContext"]["actionName"].as_str().map(str::to_owned);
            input = item.get("arguments").and_then(pretty);
            // Only user-visible result fields. Never include connector metadata.
            let result = &item["result"];
            if let Some(message) = item["error"]["message"].as_str() {
                output = Some(message.to_owned());
            } else if !result.is_null() {
                let mut body = result["content"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .map(|v| match v["type"].as_str() {
                        Some("text") => v["text"].as_str().unwrap_or_default().to_owned(),
                        Some("image" | "audio") => format!("[{}]", v["type"].as_str().unwrap()),
                        _ => pretty(v).unwrap_or_default(),
                    })
                    .collect::<Vec<_>>();
                if !result["structuredContent"].is_null()
                    && let Some(text) = pretty(&result["structuredContent"])
                {
                    body.push(text);
                }
                output = Some(body.join("\n"));
            }
            ToolAction::Mcp {
                server: field("server")?,
                tool: field("tool")?,
            }
        }
        "webSearch" => {
            if !item["results"].is_null() {
                output = pretty(&item["results"]);
            }
            ToolAction::Search {
                query: item["query"].as_str()?.to_owned(),
            }
        }
        _ => return None,
    };
    let exit_code = item["exitCode"].as_i64();
    let phase = if !done {
        ToolPhase::Running
    } else {
        match item["status"].as_str() {
            Some("declined" | "cancelled" | "canceled" | "interrupted") => ToolPhase::Interrupted,
            Some("failed" | "error") => ToolPhase::Failed,
            _ if exit_code.is_some_and(|code| code != 0) => ToolPhase::Failed,
            _ => ToolPhase::Completed,
        }
    };
    Some(ToolActivity {
        call_id: field("id").unwrap_or_default(),
        action,
        phase,
        exit_code,
        duration_ms: item["durationMs"].as_u64(),
        description: description.as_deref().map(|s| bounded(s, 256)),
        input,
        output,
        details: None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn sdk_action_descriptions_do_not_replace_input_or_describe_only_part_of_a_command() {
        let mut item = json!({"type":"commandExecution","command":"a".repeat(2000),
            "commandActions":[{"type":"read","name":"README.md"}]});
        let call = tool(&item, false).unwrap();
        assert_eq!(call.description.as_deref(), Some("Read README.md"));
        assert!(matches!(call.action,ToolAction::Command{command,..} if command.len()==2000));
        item["commandActions"] = json!([{"type":"read","name":"README.md"},{"type":"unknown"}]);
        assert!(tool(&item, false).unwrap().description.is_none());
    }

    #[test]
    fn mcp_discloses_arguments_and_result_without_private_connector_metadata() {
        let item = json!({"type":"mcpToolCall","server":"git","tool":"github.get_repo",
            "arguments":{"name":"char"}, "appContext":{"actionName":"Get repository"},
            "result":{"content":[{"type":"text","text":"Found"}],"_meta":{"private":"metadata"}}});
        let call = tool(&item, true).unwrap();
        assert_eq!(call.description.as_deref(), Some("Get repository"));
        assert!(call.input.unwrap().contains("char"));
        assert_eq!(call.output.as_deref(), Some("Found"));
    }

    #[test]
    fn retains_tool_identity_phase_and_bounded_details() {
        let mut value = json!({"type":"commandExecution", "id":"one", "command":"cat x",
            "commandActions":[{"type":"read"}], "exitCode":1,"durationMs":37,
            "aggregatedOutput":"x".repeat(100_000)});
        let start = tool(&value, false).unwrap();
        let finish = tool(&value, true).unwrap();
        assert_eq!(start.call_id, finish.call_id);
        assert_eq!(start.phase, ToolPhase::Running);
        assert_eq!(finish.phase, ToolPhase::Failed);
        assert_eq!(finish.duration_ms, Some(37));
        assert_eq!(finish.output.as_ref().unwrap().len(), 100_000);
        let preview = finish.preview().unwrap();
        assert!(preview.details.is_some());
        assert_eq!(preview.output.unwrap().chars().count(), 4097);
        assert!(matches!(
            finish.action,
            ToolAction::Command { read: true, .. }
        ));
        value["commandActions"] = json!([{"type":"read"},{"type":"unknown"}]);
        assert!(matches!(
            tool(&value, true).unwrap().action,
            ToolAction::Command { read: false, .. }
        ));
    }
}
