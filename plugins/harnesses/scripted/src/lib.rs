//! Offline harness. One poll yields at most one chunk, independent of wall time.
use char_api::{
    Capabilities, Failure, Input, Result, Session, ToolAction, ToolActivity, ToolPhase,
};
use char_core::{Archive, Harness, Output, Run};
use std::collections::VecDeque;

pub const ID: &str = "local.scripted#harness";
const FORMAT: &str = "scripted/count-v1";
pub struct Scripted;

impl Harness for Scripted {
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

    fn prepare(&self, _: &Session, input: &Input, saved: Option<Archive>) -> Result<Box<dyn Run>> {
        let count = match saved {
            None => 0,
            Some(a) if a.format == FORMAT && a.bytes.len() == 8 => {
                u64::from_le_bytes(a.bytes.try_into().unwrap())
            }
            Some(_) => {
                return Err(Failure::new(
                    "scripted.restore",
                    "The saved harness state is unreadable. Start another session.",
                    "invalid checkpoint format or length",
                ));
            }
        };
        let text = input.text();
        let mut run = Script {
            count: count + 1,
            chunks: VecDeque::new(),
            tools: VecDeque::new(),
            messages: VecDeque::new(),
            approval: None,
        };
        if text == "messages" {
            run.messages
                .extend(["First note".to_owned(), "Second note".to_owned()]);
        } else if text == "tools" {
            for (id, command, read) in
                [("one", "cat README.md", true), ("two", "echo ready", false)]
            {
                for phase in [ToolPhase::Running, ToolPhase::Completed] {
                    run.tools.push_back(ToolActivity {
                        call_id: id.into(),
                        phase,
                        action: ToolAction::Command {
                            command: command.into(),
                            read,
                        },
                        exit_code: (phase == ToolPhase::Completed).then_some(0),
                        duration_ms: (phase == ToolPhase::Completed).then_some(25),
                        output: (phase == ToolPhase::Completed).then(|| "Simulated output".into()),
                    });
                }
            }
            run.queue("**Complete** · No commands were executed.");
        } else if text == "permission" {
            run.approval = Some(false);
        } else if text == "slow" {
            run.queue("This is a slow reply. You can steer me while I am writing, switch to another session, or stop this reply. I will keep streaming in the background while you work.");
        } else {
            run.queue(&format!("Reply {} · You said “{text}”", run.count));
        }
        Ok(Box::new(run))
    }
}

struct Script {
    count: u64,
    chunks: VecDeque<String>,
    tools: VecDeque<ToolActivity>,
    messages: VecDeque<String>,
    // None means no request. Some records whether it was already shown.
    approval: Option<bool>,
}

impl Script {
    fn queue(&mut self, text: &str) {
        let mut chars = text.chars().peekable();
        while chars.peek().is_some() {
            self.chunks.push_back(chars.by_ref().take(3).collect());
        }
    }
}

impl Run for Script {
    fn poll(&mut self) -> Output {
        if let Some(text) = self.messages.pop_front() {
            return Output::Message(text);
        }
        if let Some(tool) = self.tools.pop_front() {
            return Output::Activity(Box::new(tool));
        }
        match self.approval {
            Some(false) => {
                self.approval = Some(true);
                return Output::Approval(
                    "Allow a simulated file read? No files will be accessed.".into(),
                );
            }
            Some(true) => return Output::Pending,
            None => {}
        }
        if let Some(chunk) = self.chunks.pop_front() {
            return Output::Text(chunk);
        }
        Output::Complete(Some(Archive {
            format: FORMAT.into(),
            bytes: self.count.to_le_bytes().to_vec(),
        }))
    }

    fn steer(&mut self, text: &str) {
        self.chunks.clear();
        self.queue(&format!("Following your correction “{text}”"));
    }

    fn decide(&mut self, allowed: bool) {
        self.approval = None;
        self.queue(if allowed {
            "Simulated read complete."
        } else {
            "Read skipped."
        });
    }

    fn cancel(&mut self) {
        self.chunks.clear();
    }
}
