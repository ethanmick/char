# Char

Char is a Rust workspace for a headless agent runtime and replaceable clients.
Desktop, terminal and iPhone clients use the runtime’s **Codex CLI with ChatGPT sign-in** by default.

**Codex runs without a sandbox or approval prompts.** On every new or resumed
thread, Char requests `danger-full-access` and `approvalPolicy: never`. Commands
can access files outside the project with the runtime account’s permissions.
This applies to local and shared runtimes, including work started from a paired
phone. Update and restart the runtime that owns the session to apply the change.

## Run Char

Install stable Rust, a C compiler for bundled SQLite and the Codex CLI. Use
`codex login status` to check the active account. If needed, run `codex login`
and choose ChatGPT.

Run `make help` in the repository root to list commands.

| Command | Result |
| --- | --- |
| `make desktop` | Build and launch the desktop app |
| `make ember` | Start the macOS menu-bar shell for the main Char checkout |
| `make ember-separate` | Run Ember alongside Char with a separate, persistent chat history |
| `make dev` | Launch desktop on a fresh copy of your current database |
| `make dev-cli`, `make dev-ember` | Launch the CLI or Ember on a fresh copy |
| `make dev-db` | Print a fresh database path before migrations |
| `make ui-docs` | List the bundled guides and design records |
| `make ui-agent` | Print customization instructions for another agent |
| `make ui-inspect` | List available UI overrides, slots, commands and plugins |
| `make ui-init VIEW=Header` | Export one desktop view for live editing |
| `make cli` | Build and launch the terminal app |
| `make ios` | Build, install and launch on a booted iPhone simulator |
| `make ios-demo` | Try live JSX and Git worktrees with a temporary scripted runtime in a booted iPhone simulator |
| `make ios-build` | Build the simulator bundle |
| `make ios-device` | Build and sign the iPhone app without a connected phone |
| `make ios-install` | Build, sign and install on a connected iPhone |
| `make remote` | Run the foreground server with SSH bridge access |
| `make build` | Build the workspace without launching either app |
| `make test` | Run all offline tests, including the headless UI tests |
| `make test-linux` | Build the CLI and test the server and shared crates without Node or a GUI |
| `make test-ui` | Run only the headless desktop tests |
| `make release` | Build optimized binaries and, on macOS, a locally signed `target/Char.app` |

### Freehand

Start a new chat and choose **Freehand** from the Codex menu in the composer.
Change the harness any time before sending the first message. Drafts and Git
worktree choices stay in place. Existing chats keep their harness. Set
`"default_harness": "local.freehand#harness"` in the runtime profile’s
`config.json` before starting Char to use it for new chats by default.

On iPhone, tap the harness name at the bottom of the composer to choose
from the paired runtime’s available harnesses. The selection keeps your
draft, folder and worktree options. Older runtimes and sessions that have
started show only the current harness. Configure credentials and prompts
on the computer running Char.

On desktop, click **Connect ChatGPT** below the composer and **Continue with ChatGPT**.
Authorize plan usage in the browser, return to Char and save. This is a
[separate sign-in for Char](https://developers.openai.com/siwc/token-sharing-open-source).
Char checks for GPT-6.3 Astra and requests High reasoning. Review plan limits in
[Manage usage](https://chatgpt.com/settings/usage). To use OpenAI API credits,
choose **API credits**, enter a key and save. Freehand never falls back to
API billing. Return to the original billing method to resume an existing chat.

Open **Freehand settings** in the harness menu to change the entire system
prompt or restore the default. The next submission uses the saved prompt.
`{transcript_path}` expands to the session’s editable file. There is no
automatic discovery of project instructions, skills, or additional tools.

**Bash runs with the runtime account’s full permissions.** Commands run in
the selected workspace or worktree using foreground `bash -lc`. Each command
defaults to 120 seconds. The model can specify `timeout_s` from 1 to 86,400.
Stop interrupts inference or kills the foreground process group. Bash can
access files outside the project. A worktree provides no security boundary.

For a terminal session, use `char freehand login` on the runtime Mac, start
`char`, then type `/freehand`. Use `char freehand logout` to disconnect.
`char freehand api-key` reads one key from piped standard input and selects
API billing. After signing out, choose a saved account or **Use another
account** at your next login. In the CLI, use `char freehand login new`
for a new account, or `char freehand accounts` and then
`char freehand login ACCOUNT_ID` for an existing registration.
Credentials live in the macOS login Keychain or an owner-only
file on other Unix hosts. Configure each runtime on its own host.

The [Rust plugin](plugins/harnesses/freehand) keeps its working files in
`$CHAR_HOME/freehand/sessions/<id>/`. Bash can edit `$CHAR_CONTEXT`
(`transcript.json`) to manage the next request. Char stores a separate
checkpoint and timeline in SQLite. New tool results and corrections survive
an edit. A rejected edit rolls back. Only a context overflow triggers a
tool-free attempt to summarize older items. Full command logs remain in
`output/` when previews are shortened to 40,000 characters. Treat these
files and the database as private. The prompt and tool are adapted from
[Microsoft FreeHand](https://github.com/microsoft/FreeHand) under its
[MIT license](plugins/harnesses/freehand/FreeHand-LICENSE).

### Desktop

Run `make desktop`. With Xcode installed, run `make release` and then
`open target/Char.app` to launch the macOS bundle.
Building the desktop app also requires Node.js and npm. The first build fetches a pinned Rune revision
and installs the locked SDK dependencies. The installed app includes QuickJS, React
and the TSX transformer. It runs without Node or a browser.

- Type immediately. Return sends, Shift+Return adds a line, and a follow-up during a reply steers it. Use Stop or Esc to interrupt.
- Select a tool row to inspect its input and output. Each call opens independently. Long results scroll inside the row.
- ⌘N starts a chat in the current folder on the same runtime. Use ⌘O or the composer’s folder control to choose another location. Set `CHAR_WORKSPACE` to choose the launch folder explicitly.
- ⌘B toggles the sidebar and ⌘F searches chat titles. Switching chats keeps other work running.
- Desktop, Ember and the CLI automatically use the same local runtime. If an older Char has the profile locked, let its work finish, quit it once and retry.

The [desktop entry point](apps/desktop/src/main.rs) connects the [local host](crates/host/src/worker.rs)
to the [chat workspace](plugins/workspaces/chat/src/lib.rs) through [typed requests and events](crates/api/src/client.rs).
The [desktop](crates/ui-rune/src/desktop.rs) and [iPhone](apps/ios/src/view.rs) renderers share [Rune components](crates/ui-rune/src/shared.rs). A GPUI renderer
would take the same chat state and event driver, and supply its own window,
editor, Markdown rendering, input handlers and native dialogs.

### Ember menu-bar shell

Run `make ember` from any Char worktree. It targets the main Char checkout on
this Mac. To target another Git checkout, use `CHAR_WORKSPACE=/path/to/repo make ember`.
The [bundled shell plugin](plugins/shells/ember/src/lib.rs) uses the same profile,
default harness and workspace as the desktop. `CHAR_SAFE=1` opens the standard
desktop instead.

If an older Char owns your profile without a local socket, choose **Open Separate Profile**
to keep both running. Both use the same project. Ember stores its own chats,
settings and worktrees under `~/.char/ember` (or `$CHAR_HOME/ember`). Use
`make ember-separate` to reopen that profile directly. To use your usual chats,
wait for work in the other app to finish, quit it, then run `make ember` or
choose **Retry** on the startup screen. The runtime must support one-session worktree choices.

- Click the flame or press Control+Shift+Space. Drag the flame in the panel to move it.
- Type or use macOS Dictation in the focused editor. Return or the arrow starts a
  new chat in a fresh worktree from the project's current commit. Uncommitted files
  stay in the source checkout. The regular Local/Worktree preference stays unchanged.
- Type the next request immediately. Char starts each request in order, then the
  agents run independently. **Chat started** confirms acceptance. Check progress
  and replies in the workspace. If setup fails, the request returns to the editor
  or appears under **unsent** while you are typing another one.
- Esc hides the panel. Use **Show Workspace** in the panel or right-click the
  menu-bar flame to open Chat. Closing Chat leaves the shell and work running.
- Right-click the flame and select **Quit Char** to exit. Accepted work continues on the default runtime. Panel drafts and requests still waiting to start live in memory.

### Upgrading conversation history

The runtime upgrades its profile to [schema 6](crates/storage-sqlite/migrations/006.sql)
on startup. Existing messages remain readable. Older runtime binaries cannot
open an upgraded database. Use `make dev` to try the new workspace against an
isolated copy before upgrading your everyday profile. For new calls, Char stores large tool inputs
and outputs separately and loads them when you expand the row. Earlier calls
can show only what the previous runtime saved.

### Customize the desktop workspace

On macOS, choose **Char → Customize…** in the desktop app. Describe a change
or pick an example to fill the draft. The floating window stays above your
work and keeps its own conversations in `$CHAR_HOME/customize`. Close it
with ⌘W and reopen it from the menu. ⌘N starts another customization chat.
It uses the default local harness, falling back to the first installed one.
Codex runs with its usual local permissions in the active UI folder. The
[customization instructions](docs/customize.md) guide the agent. They do
not sandbox its access to files.

For direct editing, start with `make ui-inspect`. It prints the installed SDK version, available
views and commands, local plugin manifests, profile settings and selected
shell without connecting to a runtime. The [composition guide](docs/ui-composition.md)
shows how to configure a feature, add a contribution to a slot or replace a
part while inheriting updates to its neighbors.

To take ownership of a whole region, choose `Chat`, `Customize`, `Sidebar`, `Header`,
`Welcome`, `Conversation`, `Notices` or `Composer`. Use the same `CHAR_HOME`
as the app. These commands work from a checkout or with a packaged desktop
executable, such as `target/Char.app/Contents/MacOS/char`.

On macOS, the terminal client forwards `char ui` and `char sidebar` to
`/Applications/Char.app/Contents/MacOS/char`. Plain `char` starts the terminal
client. The terminal client accepts `--home DIR` before or after the command
to select a different profile. The desktop executable uses `CHAR_HOME` directly.

If you only have Char.app, add its executable directory to your shell
path to run the desktop commands directly. In that setup, plain `char` opens
the desktop app.

```sh
export PATH="$PATH:/Applications/Char.app/Contents/MacOS"
char ui inspect
char ui show Sidebar
```

| Checkout | Desktop executable arguments | Effect |
| --- | --- | --- |
| `make ui-docs` | `ui docs [path]` | List or read the guides and design records shipped in this build. |
| `make ui-agent` | `ui agent` | Print customization instructions for another agent. |
| `make ui-inspect` | `ui inspect` | Print a JSON inventory. |
| `make ui-show VIEW=Header` | `ui show Header` | Read the shipped TSX without installing an override. |
| `make ui-init VIEW=Header` | `ui init Header` | Create `ui/Header.tsx` and missing editor declarations. Save edits to reload. |
| `make ui-restore VIEW=Header` | `ui restore Header` | Archive only the header override as a timestamped backup. |
| `make ui-types` | `ui types` | Print current declarations for comparing with an older local copy. |

To preview a single change, pipe the proposed file to `ui preview profile`
or `ui preview Header` (or another region). This runs installed view code
with synthetic data and returns before/after text and an ID. Only use trusted
plugins. Run `ui apply ID` to install it or `ui undo ID` to reverse it.
Both check for intervening edits. Proposals and originals stay in
`ui/.changes` until removed. Removing them also removes the undo history.

For a read-only comparison, try [Compare.tsx](packages/ui/Compare.tsx) as
`ui/Chat.tsx` in a disposable profile with two chats. The menus choose
sessions independently. On a wide screen the same conversation appears
twice, once with Markdown and once with plain text. Restore `Chat` to return
to the standard workspace. The [comparison tests](apps/desktop/tests/comparison.rs)
also show how to bind an independent message editor to another session.

Set the `shell` field in `$CHAR_HOME/ui/profile.json` (default
`~/.char/ui/profile.json`) to `"local.ember#shell"` to open Ember by default.
Remove the field or use `"local.desktop#shell"` for the standard desktop.
Restart Char to change native shells. `CHAR_SHELL=desktop` or
`CHAR_SHELL=ember` selects a shell for one launch. `CHAR_SAFE=1` opens the
bundled desktop with profile customizations bypassed. Keep local code and
configuration private. Only use plugins you trust.

### Customize the desktop sidebar

Run `make sidebar` and open the printed path, usually `~/.char/ui/Sidebar.tsx`.
Edit the profile copy while Char is running. Save to reload. The
[bundled sidebar](plugins/workspaces/chat/src/Sidebar.tsx) inherits the layout
from `ChatSidebar`. Override one part and keep updates to the others.

For example, show the workspace under each chat and change its icon.

```tsx
import React from "react";
import {
  ChatSidebar, Icon, SessionRow, Text,
  type SidebarProps, type SessionRowProps,
} from "@char/ui";

function Entry(props: SessionRowProps) {
  return <SessionRow {...props}
    leading={<Icon name="terminal" />}
    subtitle={<Text size={11}>{props.session.workspace || "No folder"}</Text>}
  />;
}

export default function Sidebar(props: SidebarProps) {
  return <ChatSidebar {...props} rowHeight={50} parts={{ SessionRow: Entry }} />;
}
```

Define replacements outside the root function to keep their identity stable.
`parts` accepts `NewChat`, `SearchField`,
`Heading`, `SessionList`, `HostRow`, `SessionRow`, `Leading`, `Trailing` and `Footer`.
A component returning `null` hides its part. Import the original component to
wrap it. `Leading` and `Trailing` receive the session and replace the default
icon and status respectively. The default list passes these accessories to
custom rows. A custom list owns its item rendering.

See the [component types](packages/ui/ui.d.ts), [default components](packages/ui/components.jsx)
and [composition guide](docs/ui-composition.md) for the primitives, commands and list API.

| Command | Effect |
|---|---|
| `make sidebar` | Create the sidebar entry point and editor declarations in the current profile. |
| `make sidebar-grouped` | Start with the [workspace example](packages/ui/Grouped.tsx). It puts pending approvals first, with collapsible workspace groups below. |
| `make sidebar-restore` | Archive the override next to the original as a timestamped backup and resume the bundled sidebar. |
| `make test-sidebar` | Type-check both sidebars and check patches and callbacks with 1,000 sessions. |

Run `make bench-sidebar` to compare the bundled sidebar with three experimental
layouts over the release worker's pipes. Use `make bench-sidebar SIZES="100 1000 5000"`
to check scaling. See [UI composition and performance](docs/ui-composition.md)
for measurements, limits and desktop extension points.

Both starters refuse to overwrite edits. Use the same `CHAR_HOME` as the app.
With a packaged Mac app, run `target/Char.app/Contents/MacOS/char sidebar init`,
`sidebar grouped` or `sidebar restore` directly. Use `sidebar notices` for the SDK licenses.

Char watches the profile sidebar entry and its local imports. It validates
a replacement in a separate worker when the source changes. A rejected edit leaves the running sidebar
and callbacks available. Fix the file and save again. A successful replacement
resets React hook state. Selection, search, the composer, approvals and running
agents stay in the native client. A broken override at startup or a failed
live callback falls back to the bundled sidebar. Set `CHAR_SAFE=1` on launch
to ignore the override without touching the file.

A full replacement returns one `Sidebar` with any combination of components.
Mount at most one `SearchInput` (included in `SearchField`). Use stable item IDs,
distinct placement keys and synchronous callbacks. The worker supports relative
JS and TS imports, `react` and `@char/ui`. It has no DOM, Node APIs or arbitrary
package imports. Session summaries include titles, harness IDs, workspace
names and a project ID that stays stable across worktrees on the same host.
The picker also receives workspace IDs and names. Keep the file private.
Process separation is not a hostile-code sandbox.

The [reconciler](packages/ui/react.js) emits ordered changes to the retained
[Rune tree](crates/ui-rune/src/renderer.rs). The app sends summaries on mount
and changes thereafter. Native text edits and transcript deltas stay in Rune.
Use `CHAR_UI_TRACE=1 make desktop` to log changed field names and operation
counts for every region without session contents. Use `CHAR_SIDEBAR_TRACE=1`
for just the sidebar. `make test-ui` also exercises live replacement
and a rejected edit in a temporary profile with the offline harness.

### Terminal

Start the CLI from the repository root with `make cli`.
An installed `char` or `cargo run --release` uses the same defaults.

Char opens the newest session for this folder and your default harness or creates one. Sending
a message starts Codex in the session’s working directory.
Char checks ChatGPT authentication before each submission
and leaves authentication to Codex. There is no API-key fallback.

- Enter sends text. While Codex works, send a correction to steer it.
- Ctrl+C stops the current work.
- Use `/new Review`, `/list` and `/switch 1` to manage local sessions.
  To keep an unsent draft, press Ctrl+K and type a command without the slash.
- `/event ID TEXT` submits real work to the selected harness. Reusing an event
  ID with the same text and session suppresses a duplicate request.
- Use `/history` for older messages, Page Up and Page Down to scroll, Esc to
  return, and `/help` for commands. Ctrl+D quits.

Switching sessions leaves other work running. Exiting the owning process interrupts
unfinished work. After a restart, check the result before retrying. Char
never automatically resubmits an interrupted request.

## Local execution

The first local client starts a background process from its own executable. Desktop,
Ember and the CLI attach to the same profile automatically. You can quit all three
and return while an agent runs or an approval waits. No OS service is installed.
The owner exits after three seconds with no clients and no active work. Its next
launch picks up the new executable and configuration.

Use `idle_seconds` in `~/.char/config.json` to change that delay. Zero keeps
the owner running. Use `char serve` for an explicitly managed foreground runtime.
For a lifetime tied to the first client, set `"embedded": true` or launch with
`CHAR_RUNTIME=embedded`. This choice only applies when starting a new owner.
Local access uses a private Unix socket in the profile. Leave `share` off for
local use. `--attach` requires a running owner.

## Run sessions on another machine

Local clients attach automatically. Remote access through Char’s SSH bridge is opt-in.
Each profile has a single owner. Its sessions, files, Codex installation and
sign-in stay on that machine. Connect as the same OS user who runs Char there.

**Upgrading an existing shared profile gives all attached clients owner access.**
Every attached desktop, CLI and paired phone can see all chats, approve work
and choose any directory the runtime can access. The optional `workspaces`
list suggests folders in the picker. It no longer limits access. Each chat
keeps its original checkout. OS permissions and harness approval policies
still apply. Remote access is disabled by default. An unrestricted shell using your OS account already has the same local privileges.

### Share a Mac desktop

Install Char.app on the Mini. Merge `{"share": true}` into
`~/.char/config.json` on the Mini.

Start Char.app after the previous owner exits. Leave a client connected or set `idle_seconds` to zero for persistent access.
The app includes the SSH bridge, so this machine only needs the desktop bundle
and the chosen harness. Set `share` to false and restart the **runtime** to stop remote access. Closing a client alone does not stop the default owner.

### Share a terminal or Linux server

Build the CLI with `cargo build --locked --release -p char` and put the resulting
`target/release/char` on the execution host. Run `char serve --share` in the foreground or start an
interactive client with `char --share`. Neither requires preconfigured folders.

A CLI or desktop launched against an already served profile attaches to it.
Use `char --attach` to require a running local server. Closing attached clients
leaves work running. Quitting the owner or stopping `char serve` interrupts work.
After a restart, check interrupted actions before trying them again. This
release does not install an OS service or schedule work.

Older sessions without a recorded folder are history-only until you choose one.
Wait for the profile owner to exit, then run `char bind --session 3 --workspace /path/to/project`
on the owning machine with the original folder and session ID. Use the same
`--home` if you use a custom profile. A binding cannot be changed.

### Pair an iPhone

Building the iPhone client requires Node.js and npm for the bundled React SDK. Use Xcode with the iOS 27 SDK for the resizing iPhone Duo experience. The
deployment target is iOS 17. On an Apple silicon Mac, boot a simulator, then run

```sh
rustup target add aarch64-apple-ios-sim
make ios
```

With several simulators running, use `IOS_DEVICE=<simulator-uuid> make ios`.
For hardware, run `rustup target add aarch64-apple-ios` once. Use
`make ios-device` to create a signed `target/aarch64-apple-ios/Char.app`.
Connect and unlock the phone, then run `make ios-install`. If Xcode knows
about multiple physical iPhones, use `IOS_DEVICE="phone name" make ios-install`.

The [signing helper](scripts/sign-ios) uses an installed iOS development
profile and its matching Apple Development identity in Keychain. It defaults
to team `X5BAWYYBBG` and bundle ID `local.char.ios`. Set `IOS_TEAM` for another
team or `IOS_SIGN_IDENTITY` to select a certificate by fingerprint. On install,
the profile must cover the selected phone. Renew missing or expired profiles
and certificates in Xcode. Signing credentials stay on the Mac.

1. On the computer, enable SSH (Remote Login on macOS) for the account running
   Char and start sharing as above. The phone needs a network route to it.
2. Choose **Pair a runtime** on the phone and copy its command. Run it on
   the computer as the sharing user. If only Char.app is installed, substitute
   `/Applications/Char.app/Contents/MacOS/char` for `char`. Use a stable
   executable location as the device key refers to that path.
3. Append `--host mini.local` or another reachable name if needed. The defaults
   use the Mac’s local hostname or the server hostname and port 22.
   Use `--port`, `--home` or `--host-key` for a custom SSH port, Char
   profile or Ed25519 host public key file.
4. Copy the entire `char1-` code from that trusted terminal. Tap **Paste pairing
   code** or paste it into the field and submit. Repeat with **+** for each
   runtime. Each pairing has a distinct device key stored in the iOS Keychain.
5. Open a chat or select **New chat** and **Browse folders**. Browse from
   the host account’s home, including parent directories, and tap **Use this
   folder**. The ten most recently opened folders are saved on this phone.
   Unfold the Duo to switch chats beside the open conversation.

`char pair` adds a restricted, bridge-only command to `~/.ssh/authorized_keys`
for that device public key. It needs a running shared profile and an SSH server
using this file. Pair only your devices. **Manage runtimes** lets you forget
a pairing on the phone. To revoke it on the computer, remove the corresponding
public key line ending in `char-<runtime-id>` and disconnect any active bridge.
Several phones can have that same comment. Match the key from the pairing
command as well.

### Connect from the laptop or Mini

Verify SSH access and the host key for each destination first. The OpenSSH
connector uses noninteractive authentication and strict host verification.
Use your SSH alias or tailnet hostname. Run these examples on each controlling
machine, substituting its reachable destinations and remote executable paths.

```sh
char hosts add Mini admin@mini --bin /Applications/Char.app/Contents/MacOS/char
char hosts add Linux ops@server --bin /usr/local/bin/char
char hosts
char workspaces --host Mini
char --host Mini --workspace char
char --host Linux --session 1
```

Use `--profile /absolute/remote/profile` on `hosts add` for a nondefault remote
profile. `--home DIR` always selects the profile on the machine running the command.
Each entry pins the destination's runtime ID in the client's `hosts.json`. To
change an entry, check the new target, run `char hosts remove Mini` and add it
again. The same OS account has interactive control, including approvals.
Never copy a profile to create a second independent host with the same ID.

Reopen the desktop after editing the host list. Click the folder in the composer
or press ⌘O. Select the runtime name at the top to switch machines. Choose a saved
folder or **Browse folders…** to start a new chat. On this Mac, Browse opens the
system folder dialog. On a remote runtime, navigate from its home directory or
enter an absolute path and press Return, then choose **Use this folder**. Drafts
stay with their original chats.

In the CLI, `/list` and `/switch` apply
to the selected host. Use `--workspace /absolute/path/on/host` for a new folder or specify a known
workspace by its ID or unique folder name.

If SSH drops, the desktop marks that host offline and keeps its last visible
state in memory. Retry after restoring connectivity. The CLI can be reopened
with the same host and session. No work runs locally as a fallback. A pending
approval waits on the owning runtime even with no clients attached.

See [ADR 0003](docs/adr/0003-session-hosts/README.md) and the
[application contract](docs/adr/0003-session-hosts/design.md#implemented-client-surface).

## Parallel chats with Git worktrees

In a new chat in a Git project, choose **Local** to work in the open folder
or **Worktree** for an isolated checkout. Char remembers the last mode per
project folder, starting with Local. When you enable Worktree on desktop or iPhone, Char uses the locally recorded
default branch of origin when available, falling back to **HEAD**. It remembers
that default for future chats when you choose a mode or branch. Existing drafts
keep their own base. Select a branch to follow that branch’s tip
instead. The picker lists local branches and locally known remote branches.
Char does not fetch or copy uncommitted files.

The [iPhone plugin guide](docs/iphone-plugins.md) covers the simulator demo,
device setup and live editing of the Worktree component on the runtime.

In the terminal, start a chat with `/new`, then use `/worktree` for HEAD,
`/worktree main`, `/worktree origin/main`, or `/local` before sending.
The first message creates a detached checkout. Several chats can use the same
base. Click **Worktree** in an active chat to copy its path. Use a branch
if you want to publish commits.

Char creates a fresh child in `~/.char/worktrees` or the profile’s
`worktrees` directory. To change the parent, set `worktree_root` in
the profile’s `config.json` and restart Char.

```json
{"worktree_root":"~/Developer/Worktrees"}
```

Absolute paths and paths relative to the profile also work. The parent can
contain other files. Git needs write access to its repository metadata too.

### Archive and restore

Use **Archive chat** in the title bar after a reply finishes. Char opens a new
chat in the same project. The sidebar and search show only active chats.
To restore an archived chat, use `/list`, `/switch ID` and `/restore` in the terminal.

- History and drafts stay in Char. Archiving a Local chat leaves the folder alone.
- For a clean managed checkout, Char pins its commit under `refs/char/archives/`
  in the original repository and removes the checkout. Restore uses that exact
  commit at the original path in detached mode, even if a branch moved.
- Char keeps checkouts with edits, untracked or ignored files (including
  build output), a Git lock, or another chat using the directory. It never
  automatically commits, stashes or force-removes work.
- Keep the original repository, profile and Codex thread. Local Git references
  are not a backup. Restore cannot recover a retained folder you deleted.

See [session hooks](docs/session-hooks.md) for the plugin contract.

## Storage

Char uses `~/.char` by default. Set `CHAR_HOME` or pass `--home DIR` to the CLI to use
another profile. One runtime opens a profile at a time. The local
`char.sqlite3` database contains plaintext conversations, tool activity,
drafts, event IDs and harness checkpoints. Keep it private.

Char binds a Codex conversation to the original folder, ChatGPT user ID and
Codex thread. Return to that folder to continue, or use `/new` in another
folder. The local timeline stays readable offline. Resuming requires the
original Codex thread. The captured conversation and tool items cannot
reconstruct a deleted native thread.

## Development database copies

Use `make dev`, `make dev-cli` or `make dev-ember` to run your checkout
against a new snapshot of `$CHAR_HOME/char.sqlite3` (default `~/.char/char.sqlite3`).
The source can stay open. Python 3 uses SQLite online backup to include committed
WAL changes. The script prints the new profile path and keeps it for inspection.
Each launch creates a new directory under `~/.char-dev`.

To test SQL or migration code before the candidate opens the copy, run:

```sh
db=$(make -s dev-db) && sqlite3 "$db"
```

To reopen that same copy, use `CHAR_HOME="$(dirname "$db")" cargo run --locked -p char-desktop --features scripted`.
The copy gets a new runtime ID. It retains private history and drafts. It starts
offline with Scripted for new conversations and no Codex restoration, SSH hosts,
or pairing setup. Imported worktree bindings cannot be archived or restored.
The copy isolates SQLite data, not filesystem or network access by your code.
Creating new worktrees still updates Git metadata in the selected repository.
Remove private copies when finished, after cleaning up any new worktrees.

## Offline development

`make test` uses temporary profiles, an injected scripted harness
and a stub App Server. It requires no sign-in or model calls. Both default executables exclude the scripted harness.

Add renderer-independent chat tests in [chat.rs](apps/desktop/tests/chat.rs).
The [headless tests](apps/desktop/tests/ui.rs) run the desktop binary and check
Rune's element tree after starting a new chat or sending a message and receiving
a reply. Native macOS dialogs need a separate check in a real window.

To test manually, `cargo run --features scripted` adds the `/scripted` command.
Use it before sending any test messages. For an entirely offline profile,
set the default harness explicitly in that profile’s `config.json`.

```sh
profile=$(mktemp -d)
echo '{"default_harness":"local.scripted#harness","tick_ms":65}' > "$profile/config.json"
cargo run --features scripted -- --home "$profile"
```

To exercise the same offline profile in a window after quitting the CLI,
run `CHAR_HOME="$profile" cargo run -p char-desktop --features scripted`.

Try `slow` to steer a simulated response or `permission` to review a simulated
request. Respond with `/allow` or `/deny`.

The default harness setting is `local.codex#harness`. The interactive poll
interval accepts 1–1000 milliseconds. Existing sessions keep their original
harness binding.

For piped input, use `/wait` to let the current work finish or reach an
approval before sending more lines. End of input waits for replies and
reports unresolved approvals for embedded runs. `/quit` exits immediately.

## Checks

[GitHub Actions](.github/workflows/ci.yml) runs two jobs on pull requests and
pushes to `main`. Both use Rust 1.99.0. Neither needs a Codex login.

On Linux, check formatting and exercise the CLI and server.

```sh
cargo fmt --all --check
make test-linux
```

On Apple silicon with Xcode and Node.js 24, build and test the full workspace.
`make test` includes the scripted desktop tests and TypeScript SDK checks.
The last step builds the iOS simulator app without launching it.

```sh
rustup target add aarch64-apple-ios-sim
make build
cargo clippy --workspace --all-targets --all-features --locked -- -D warnings
cargo test --workspace --locked
make test
make ios-build
```

- [Runtime and implementation order](docs/adr/0002-char-runtime/README.md)
- [Plugin architecture](docs/adr/0001-extensible-workspaces/README.md)
