# Worktree controls on iPhone

Open **New chat**, choose a Git folder and turn on **Worktree** above the message field. Tap the branch to search for another starting point. Only the first send allocates a checkout. Turning the toggle off uses the selected folder. After the chat starts, the composer shows a read-only Worktree label for isolated chats.

## Try it without credentials

On an Apple silicon Mac with Xcode, Node, npm and Rust, install the simulator target and boot an iPhone simulator. Run these commands at the repository root.

```sh
rustup target add aarch64-apple-ios-sim
make ios-demo
```

Use `IOS_DEVICE=<simulator UUID> make ios-demo` if several simulators are running. This installs the debug simulator app, launches it with a separate phone profile and keeps a temporary Char server running in the terminal. The demo uses a private Unix socket, a scripted assistant and real Git. It needs no SSH pairing, model credentials or changes to your usual profile.

The repository is on `feature` and has a local record of the remote default `origin/main`. Turn on Worktree and send a message. Inspect the new checkout under the printed worktrees directory. Its Readme.md should say “Main branch”. Start a second chat in the same folder and pick `feature` to get “Feature branch”. You can also edit the printed TSX file before sending. Change the toggle label and save to see it reload within about a second.

Ctrl-C stops the demo server. Its temporary directory remains available for inspection. A regular launch uses the normal simulator profile. The demo connector is excluded from device builds.

## Try it on a phone

Build and restart **the runtime that owns the folder**. For a headless runtime build with `cargo build --locked --release -p char` and deploy the resulting `target/release/char` to your usual executable path. For an embedded desktop runtime use `make release`. Let active replies finish before restarting the owner. Existing pairings use the same executable location and profile ID.

Install the matching client with `make ios-install` from a Mac that has the iOS Rust target, signing profile and paired device. See [pairing and signing](../README.md#pair-an-iphone). Pair only trusted hosts. A paired host supplies executable plugin code as well as session data.

To customize the phone view, run this on the owning machine from a source checkout. The copy preserves existing edits.

```sh
profile="${CHAR_HOME:-$HOME/.char}"
mkdir -p "$profile/ui"
cp -n plugins/session/worktree/ui/iPhone.tsx "$profile/ui/Worktree.ios.tsx"
```

Move the override out of the ui directory to restore the built-in component. Only this registered filename is served. An invalid module or failed callback leaves the editor and Send available. If worktree mode is active, the fallback shows the selected base and **Use Local**. Correct the source and save to retry. Files larger than 64 KiB, unreadable files and symlinks are ignored.

## How the view runs

The runtime advertises plugin ID, platform, slot, SDK version and SHA-256 digest in the catalog. The phone subscribes to compatible views over the existing connection. The runtime omits source already cached in memory for that runtime and pushes changes to subscribers. An older server has no catalog entries, so the phone never sends it the new request. An older client never subscribes.

The first supported placement is `composer.setup` for the built-in Git hook. It uses the existing worktree session data and configuration command. The [component](../plugins/session/worktree/ui/iPhone.tsx) imports React and [@char/ios](../packages/ui/ui.d.ts). Compose rows, columns, text, buttons, toggles and a picker. The native picker owns branch search and selection. React state belongs to one mount. A new setup revision, session, connection loss or source change unmounts it.

The phone transforms single-file TSX with the same bundled Sucrase and React reconciler used on desktop. A dedicated QuickJS interpreter runs off the UI thread with a 32 MiB heap limit and deadlines for loading and callbacks. Rune renders a bounded snapshot of up to 48 nodes. The component receives its current value, local value and default base. A native press can request one configuration value from the session's allowed choices. The client checks the mount and setup revision, and the runtime checks the guard again before applying a command. The plugin has no bridge to the draft, credentials, filesystem, network or arbitrary commands.

The digest identifies content for caching. Trust comes from the paired runtime and the code installed there. The interpreter runs in the app process. This is intended for trusted personal plugins. Independent package installation, other placements and App Store distribution are outside this first implementation.

## Verification

`cargo test --locked -p char-ios --bin char-ios` drives the phone's Rune controls against a real socket runtime, SQLite and a temporary Git repository. `cargo test --locked -p char-views` checks module errors, callback timeouts and stateful React interactions. `make test-sidebar` checks the shared React SDK and type-checks the bundled TSX.
