# A standalone Rust workspace

[Architecture decision](../README.md) · [All examples](README.md)

This small application owns a counter and builds a native workspace description. The peer is runnable with Rust and Cargo. A host that implements this example protocol supplies the sidebar, tab bar, buttons and event routing. The peer links no UI toolkit.

## Build

Create a binary crate with `cargo new --bin counter`. In that crate run `cargo add serde_json@1`, replace src/main.rs with the following code, then run `cargo build --release`.

```rust
use serde_json::{json, Value};
use std::io::{self, BufRead, Write};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut count = 0_u64;
    let mut output = io::stdout().lock();
    for line in io::stdin().lock().lines() {
        let request: Value = serde_json::from_str(&line?)?;
        let id = &request["id"];
        let response = match request["method"].as_str() {
            Some("view/open") | Some("view/action") => {
                if request["method"] == "view/action"
                    && request["params"]["handler"] == "increment"
                {
                    count += 1;
                }
                json!({
                    "jsonrpc": "2.0",
                    "id": id,
                    "result": {
                        "title": "Counter",
                        "tabs": [{
                            "title": "Today",
                            "blocks": [
                                { "text": format!("Count {count}") },
                                { "text": "Increment", "handler": "increment" }
                            ]
                        }]
                    }
                })
            }
            _ => json!({
                "jsonrpc": "2.0", "id": id,
                "error": { "code": -32601, "message": "Unknown method" }
            })
        };
        writeln!(output, "{response}")?;
        output.flush()?;
    }
    Ok(())
}
```

## Exercise the peer

Pipe these two newline-delimited messages to the same running executable. The first response contains Count 0. The second contains Count 1. State lasts for the process lifetime.

```jsonl
{"jsonrpc":"2.0","id":1,"method":"view/open","params":{}}
{"jsonrpc":"2.0","id":2,"method":"view/action","params":{"handler":"increment"}}
```

## Package

Copy the compiled executable to bin/counter in a package with this manifest. Sign the executable and package for the intended platform. Install the package in the profile's extension directory.

```json
{
  "id": "org.example.team.counter",
  "version": "1.0.0",
  "requires": { "hostApi": "^1.0" },
  "entries": [
    { "id": "counter", "runtime": "executable", "path": "bin/counter" }
  ],
  "contributes": [
    { "id": "workspace", "slot": "navigation.rail",
      "title": "Counter", "entry": "counter", "activate": "onOpen" }
  ],
  "permissions": ["native.execute"]
}
```

The example covers the view messages only. A production adapter also negotiates capabilities, bounds message sizes, supports cancellation and handles retries of mutating requests with delivery IDs. Keep stdout for the protocol. Route logs to a separate diagnostic stream.

For a diff browser, the same process can maintain a private index and return a requested line range. Selecting another page sends a small action rather than serializing the full document.
