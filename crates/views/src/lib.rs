pub const SDK: &str = include_str!(concat!(env!("OUT_DIR"), "/react.js"));
pub const NOTICES: &str = concat!(
    include_str!(concat!(env!("OUT_DIR"), "/notices.txt")),
    "\nFreeHand prompt and Bash tool, adapted for Char\n",
    include_str!("../../../plugins/harnesses/freehand/FreeHand-LICENSE")
);

use rquickjs::{Context, Function, Runtime};
use serde::Deserialize;
use serde_json::{Value, json};
use std::{
    cell::Cell,
    rc::Rc,
    sync::mpsc::{self, SyncSender},
    thread,
    time::{Duration, Instant},
};

/// Small, atomic native frames. No host commands, plugin-selected paths or
/// connections are exposed to this interpreter.
#[derive(Debug, Deserialize)]
pub struct Frame {
    pub tree: Node,
    pub configure: Option<String>,
}
#[derive(Debug, Deserialize)]
pub struct Node {
    pub id: u32,
    #[serde(flatten)]
    pub kind: Kind,
    pub children: Vec<Node>,
}
#[derive(Debug, Deserialize)]
#[serde(tag = "type")]
pub enum Kind {
    View,
    Box {
        direction: Option<String>,
        gap: Option<f32>,
    },
    Text {
        text: String,
    },
    Pressable {
        label: String,
    },
    Toggle {
        label: String,
        value: bool,
    },
    Picker {
        label: String,
        value: String,
    },
}
impl Node {
    fn valid(&self, depth: usize, remaining: &mut usize) -> bool {
        if depth > 8 || *remaining == 0 {
            return false;
        }
        *remaining -= 1;
        let ok = match &self.kind {
            Kind::View => depth == 0 && !self.children.is_empty(),
            Kind::Box { .. } => true,
            Kind::Text { text } => text.len() <= 512 && self.children.is_empty(),
            Kind::Pressable { label } => {
                label.len() <= 256
                    && self.children.len() == 1
                    && matches!(self.children[0].kind, Kind::Text { .. })
            }
            Kind::Toggle { label, .. } | Kind::Picker { label, .. } => {
                label.len() <= 256 && self.children.is_empty()
            }
        };
        ok && self.children.iter().all(|n| n.valid(depth + 1, remaining))
    }
}

pub struct Press(pub u32, pub Value);
pub type Output = Result<Frame, &'static str>;

/// Drop the sender to unmount. A failed evaluation destroys its context.
pub fn mount(
    source: String,
    props: Value,
    publish: impl Fn(Output) + Send + 'static,
) -> std::io::Result<SyncSender<Press>> {
    let (tx, rx) = mpsc::sync_channel(1);
    thread::Builder::new()
        .name("char-view".into())
        .stack_size(4 << 20)
        .spawn(move || {
            if let Err(error) = run(&source, props, rx, &publish) {
                publish(Err(error));
            }
        })?;
    Ok(tx)
}

fn run(
    source: &str,
    props: Value,
    rx: mpsc::Receiver<Press>,
    publish: &impl Fn(Output),
) -> Result<(), &'static str> {
    let runtime = Runtime::new().map_err(|_| "engine")?;
    runtime.set_memory_limit(32 << 20);
    runtime.set_max_stack_size(1 << 20);
    let deadline = Rc::new(Cell::new(Instant::now() + Duration::from_secs(2)));
    let limit = deadline.clone();
    runtime.set_interrupt_handler(Some(Box::new(move || Instant::now() >= limit.get())));
    let context = Context::full(&runtime).map_err(|_| "context")?;
    context.with(|ctx| {
        ctx.eval::<(), _>(SDK).map_err(|_| "sdk")?;
        let mount: Function = ctx.eval("Char.mountSetup").map_err(|_| "sdk")?;
        let step: Function = mount.call((source,)).map_err(|_| "module")?;
        let mut msg = json!({"props":props});
        loop {
            let raw: String = step.call((msg.to_string(),)).map_err(|_| "render")?;
            if raw.len() > 64 * 1024 {
                return Err("size");
            }
            let frame: Frame = serde_json::from_str(&raw).map_err(|_| "frame")?;
            if !matches!(frame.tree.kind, Kind::View)
                || !frame.tree.valid(0, &mut 48)
                || (frame.configure.is_some() && msg.get("click").is_none())
            {
                return Err("invalid frame");
            }
            publish(Ok(frame));
            let Ok(Press(id, value)) = rx.recv() else {
                return Ok(());
            };
            deadline.set(Instant::now() + Duration::from_millis(250));
            msg = json!({"click":{"id":id,"value":value}});
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    fn fixture(source: &str) -> (SyncSender<Press>, mpsc::Receiver<Output>) {
        let (tx, rx) = mpsc::channel();
        let worker = mount(
            source.into(),
            json!({"value":"local","defaultValue":"refs/remotes/origin/main","local":"local"}),
            move |out| {
                let _ = tx.send(out);
            },
        )
        .unwrap();
        (worker, rx)
    }
    #[test]
    fn worktree_toggle_uses_the_runtime_default() {
        let (worker, rx) = fixture(include_str!(
            "../../../plugins/session/worktree/ui/iPhone.tsx"
        ));
        let f = rx.recv_timeout(Duration::from_secs(5)).unwrap().unwrap();
        let toggle = &f.tree.children[0].children[0];
        assert!(matches!(toggle.kind, Kind::Toggle { value: false, .. }));
        worker.send(Press(toggle.id, json!(true))).unwrap();
        assert_eq!(
            rx.recv_timeout(Duration::from_secs(2))
                .unwrap()
                .unwrap()
                .configure
                .as_deref(),
            Some("refs/remotes/origin/main")
        );
    }
    #[test]
    fn local_state_and_interruptible_callbacks() {
        let (worker, rx) = fixture(
            r#"import React from 'react';
import {Button} from '@char/ios';
export default function Entry() {
 const [open,setOpen]=React.useState(false);
 return <Button onClick={()=>{if(open)while(true){} setOpen(true)}}>{open?"Close":"Open"}</Button>;
}"#,
        );
        for expected in ["Open", "Close"] {
            let f = rx.recv_timeout(Duration::from_secs(4)).unwrap().unwrap();
            let button = &f.tree.children[0];
            assert!(matches!(&button.kind,Kind::Pressable{label} if label==expected));
            worker.send(Press(button.id, json!(null))).unwrap();
        }
        assert!(rx.recv_timeout(Duration::from_secs(3)).unwrap().is_err());
    }
    #[test]
    fn rejects_bad_modules_and_mount_side_effects() {
        for source in [
            "invalid !",
            "import x from 'fs';export default () => x()",
            "export default ({configure})=>{configure('local'); return null}",
        ] {
            let (_worker, rx) = fixture(source);
            assert!(rx.recv_timeout(Duration::from_secs(4)).unwrap().is_err());
        }
    }
}
