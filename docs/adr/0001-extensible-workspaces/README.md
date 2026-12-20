# ADR 0001 — A native workspace with replaceable product features

| Record | Detail |
| --- | --- |
| Status | Proposed for adoption |
| Date | 2026-12-17 |
| Scope | Desktop shells, companion clients, first-party features, third-party extensions and team distributions |

This record describes the extension system we want to ship. [ADR 0002](../0002-char-runtime/README.md) defines the runtime it builds on, the first usable application and the order of implementation.

## Decision

**Ship a complete, opinionated application as a default profile of plugins on a small Rust host.** The host owns correctness, performance and trust. Plugins decide how people organize work, which services they use and how they interact with them. A person can change a single control, replace a service or install an entire workspace in the signed application they already use.

The unit of customization should match the user's intent. Adding a provider icon to a session row should leave the rest of the sidebar, including future improvements, in the product team's care.

[Minimal examples](examples/README.md) · [Customization levels](#two-independent-design-choices) · [Architecture](#architecture-and-ownership) · [Contributions](#contributions-and-services) · [Naming](#plugin-and-contribution-ids) · [User experience](#how-people-change-the-application) · [Acceptance](#consequences-and-acceptance)

## Product philosophy

People should be productive on first launch. We own the quality of that experience, including the choice of defaults, visual design, keyboard behavior, accessibility, performance and recovery. Nobody should need to shop for plugins to start work.

Developers and teams have legitimate differences in workflow. When someone asks for a specialized feature, ask **what reusable capability would let them build it themselves?** A ticket integration belongs in a plugin. The ability to group sessions by a stable external ID belongs in the platform. The product team maintains the shared capability, and the integration can evolve independently.

A specialized request has a path to adoption. Help the requester install an existing extension or create a local one, share a small package and collect feedback from people who choose to use it. Promote it into a curated profile when its value and maintenance are clear. Preserve its stable IDs, settings and data if it becomes a default.

Use the public contracts for first-party features. If a bundled feature needs a special privilege, name the capability, document its boundary and test the equivalent third-party flow. Keep permissions, approvals and recovery under host control even in a fully customized profile.

## Two independent design choices

### How much should change?

Use the smallest change that fully expresses the request. Larger changes transfer more responsibility for behavior, compatibility and maintenance to the plugin author.

| Level | User intent | Contract | Example |
| --- | --- | --- | --- |
| 1. Configure | Change visibility, order, placement, appearance or a preference | A profile override on a stable ID | [Hide dictation](examples/profile.md) |
| 2. Contribute | Add something beside existing features | Register in a named slot or command registry | [Add a ticket button or provider icon](examples/composition.md) |
| 3. Replace | Keep the surrounding experience and change one implementation | Select a provider or a replacement component | [Switch to local live dictation](examples/dictation.md) |
| 4. Extend | Change organization, rendering or behavior within an existing feature | Supply a grouping, hierarchy, decoration or component wrapper | [Group sessions under tickets](examples/composition.md) |
| 5. Rebuild | Own a whole sidebar, panel or workspace | Register a destination and compose its regions | [Build a workspace in React](examples/react.md) or [Rust](examples/native.md) |

### How should it run?

The host accepts four authoring paths. A package may combine them. For example, a React settings panel and a native transcription worker can ship together.

| Path | What the author supplies | When to use it |
| --- | --- | --- |
| [Configuration](examples/profile.md) | A declarative, validated profile patch | Layout, shortcuts, visibility, defaults and provider selection |
| [JavaScript or React](examples/react.md) | A pure view function or JSX/TSX components in an isolated script worker | Most interactive features and agent-authored changes |
| [Native executable](examples/native.md) | A separately compiled program implementing the versioned protocol | Providers, background work, large datasets, local models and complete host-rendered applications |
| [Custom GPU surface](examples/surface.md) | A renderer executable and a platform graphics adapter | Interactive scenes, specialized editors or visualizations needing control over pixels |

All four install independently of the host build. A new native primitive or privileged operation outside the published contract requires a host release. A team can also compile a specialized distribution from source when it needs to change the host itself.

## Architecture and ownership

```text
Shipped profile + team policy + personal and workspace overrides
                              │
                  Resolved contribution registry
                  ┌───────────┴───────────┐
             Views and commands       Service providers
                  │                       │
           Native view updates       Requests and events
                  └───────────┬───────────┘
                       Rust host
          Rendering · sessions · storage · permissions
              Native components · process supervision
                              │
                 OS window, input and GPU
```

**The host owns the latency-sensitive work.** It handles text editing, input methods, selection, focus, layout, accessibility, scrolling, virtualization, incremental Markdown, stream pacing, animation, GPU composition and cancellation. It also owns the contribution registry, session identities, storage boundaries, credential broker and plugin supervisor.

**Plugins own product decisions.** They choose navigation, tabs, side panels, grouping, filters, composer controls, worktree workflows, providers, integrations, themes and orchestration. A rail destination can replace the entire working area. A panel can appear beside an existing chat without taking ownership of that chat. A user can disable every optional feature and still reach a working recovery shell.

**The extension contract is the common boundary.** React and native executables can produce the same host-rendered view descriptions. The host dispatches events to the owning plugin. Stable control IDs and handler IDs keep executable code and closures in their originating process. A custom surface uses the same lifecycle and command system with a separate graphics transport.

### Shells, workspaces and orchestration

The application may have **zero visible windows**. A profile selects an application shell, itself a replaceable plugin. The shell decides how to enter Char, which surfaces appear together and when to ask for attention. The familiar desktop shell opens a Chat workspace. A menu-bar shell can start in the background, open a movable input panel, dismiss it after dispatch and open the same Chat workspace on demand. A third shell could organize the day around pending decisions and completed work.

Keep three choices independent.

- **Shell.** Request windows, floating panels, overlays, menu-bar items, global shortcuts and notifications through host-managed capabilities. Bind entry points to commands. The host owns OS registration, focus, accessibility, display boundaries, permission checks, conflicts, cleanup and recovery. A shortcut or tray failure must leave a way back into Char.
- **Workspace.** Present a coherent view of work. Mount a workspace in different surfaces, even concurrently. Selection, search and presentation belong to each view. No application-wide current session, project, agent or conversation is required. Stable session references let a person inspect the same work in Chat, Activity or a review board.
- **Orchestration.** Decide how a request becomes work, which authorized runtimes and agents participate, how they share results and when to interrupt the person. A one-shot command can start one session. A coordinator may instead manage many. Neither needs a visible transcript. Replacing a shell leaves these policies and outstanding work intact.

Closing a panel or the last workspace, reloading a view and quitting a runtime owner are distinct actions. Keep connections and event processing alive without visible windows. Report dispatch acceptance separately from completion. Preserve unsent input on failure and reconcile uncertain delivery before retrying. Show where work went and let the person inspect or stop it. [ADR 0003](../0003-session-hosts/README.md) defines execution lifetime, including the effect of quitting an embedded owner and disconnecting from a remote host.

A package can contribute a desktop shell and smaller views in native iPhone slots. Share service contracts, command identities, session references and state across authorized clients. Advertise supported surfaces per platform. A decision reached on the phone must update the desktop without requiring either client to reproduce the other's window layout.

### React and native composition

Use standard React with a custom renderer targeting the native component tree. React owns component identity and reconciliation. The renderer translates commits into host operations, and Rust owns native layout and paint. The installed host transforms JSX and TSX, runs components in a retained worker and applies validated view updates in Rust. Authors can use keyed components, composition, context and supported hooks without a browser or a separately installed JavaScript runtime. Publish the supported React features and modules explicitly. DOM, CSS, browser timers and arbitrary package imports are outside the base contract.

Expose the same components our team uses, from buttons, menus and layout containers to session rows, trees, editors, model and worktree pickers, conversations, diff viewers and virtualized lists. A plugin can use a component unchanged, supply named children, wrap the inherited implementation or replace it. Wrappers receive the next implementation directly so they cannot accidentally resolve themselves. Native controls retain their platform behavior wherever they appear.

A conversation component accepts a session handle. Rust consumes the stream and updates the visible text. A plugin interested in status receives a change of status. It does not have to receive every token, reconstruct the transcript or redraw on every frame. The same rule applies to large lists and source documents.

Compose the bundled Chat workspace through the public components. Use replaceable parts for a single implementation and additive slots for independently installed controls. Allow authors to change grouping, filtering and sort order without rebuilding the session list. Group by stable project identity across worktrees. Expose header actions, welcome content, host and workspace pickers, composer tools, setup and archive states, message presentation, tool groups and contextual notices. Keep the editor, draft, variable-height history, scroll anchor, streaming Markdown, approval decisions and accessible diagnostics native. Supply structured tool events for custom presentations. A fixed-height sidebar list cannot model a growing response.

### Incremental UI updates

Keep a native tree for each mounted plugin view using `rune-embed` and its `TreeStore`. Send a full tree on first mount. For subsequent updates, compute the diff in the plugin process, before serialization. The React renderer translates mutations from `react-reconciler` into patch operations. Native plugins can emit the same operations directly or use the SDK to compare successive trees by stable node ID.

Batch changes from one commit into a single ordered patch. For example, renaming a session sends one `SetText` operation for its title. Reordering a row uses `MoveChild` and preserves its identity. Send nothing when the view is unchanged. The host validates and applies the batch atomically, reuses unchanged subtrees and preserves native editing state. If the patch targets a stale revision, keep the last valid view and request a fresh snapshot for that view alone.

### Contributions and services

**Install a plugin once. Place its contributions independently.** A package owns its version, permissions, shared services and lifecycle. It can register any number of workspaces, views, commands, placements and providers. One plugin can add a rail destination with a sidebar, expose New Chat in the ⌘K palette and bind a shortcut. The palette command works even when another workspace is active.

Use one registry. Each contribution declares a local ID, a target slot and either an implementation or a reference to an existing contribution. A slot defines what it accepts, its scope and whether it accepts one or many items. A manifest and the equivalent SDK registration produce the same records. Each new surface consumes this contract. Plugins can expose named slots in their own layouts, so another author can extend them without editing the original plugin.

Define an action once as a command. Its title, icon, arguments, availability rules and handler live with the command. Buttons, menus, shortcuts, plugins and agents invoke it by ID. Each placement owns its order, visibility and any narrower context condition. The host can list commands from manifest metadata, evaluate conditions without starting workers and load the handler on first invocation. Recheck availability and authorization at dispatch.

Hiding the rail item leaves the palette command available. Disabling the command makes its references unavailable. Disabling the package withdraws all its contributions together. Keep unresolved references dormant until their exact target returns.

- **Additive slots** accept multiple contributions. Preserve explicit user order, then resolve declared before/after anchors and default order with stable IDs as a tie-breaker. Missing anchors fall back to the slot's default position. Report conflicting constraints and keep a deterministic usable order.
- **Exclusive roles** have one selected implementation per scope. Installing another provider makes it available. Selection remains explicit. Never let installation order override user choice.
- **Presentation and service selection are independent.** Hide a microphone button, disable the feature, change its provider or replace its controls separately. A shared provider change reaches every authorized caller, including shortcuts.
- **The host handles shared interaction rules.** Overflow, focus, keyboard navigation, accessible labels, theme, reduced motion and failure recovery apply equally to built-in and contributed controls.

See [one plugin across multiple surfaces](examples/composition.md) and [the dictation contract](examples/dictation.md).

### Plugin and contribution IDs

Use the [package and contribution identities in ADR 0002](../0002-char-runtime/README.md#configuration-and-identity). For example, `com.acme.assistant#chat.new` and `com.studio.review#chat.new` are different commands. Both may display **New Chat**. Show the owning plugin alongside ambiguous labels in the palette.

- Use lowercase letters, digits and hyphens for each name segment. Dots separate segments inside a local ID. Keep versions, display names and translations separate from identity.
- Authors declare local IDs once. The host qualifies them using the registering package's identity. A short reference such as `chat.new` resolves only within that package. Use fully qualified IDs across packages and in saved profiles, links and protocol messages. Never search for a matching suffix.
- Host slots such as `navigation.rail` are shared API names. Plugin-defined slots follow the same qualification rule as other contributions. Bind published namespaces to verified publisher identities. Give unpublished plugins a persistent local namespace so development needs no registry account.
- Reject duplicate local IDs within a package and unauthorized claims to an existing package ID. Keep IDs stable across upgrades. A rename requires an explicit migration. Resolve competing shortcuts through user preferences and expose unresolved conflicts in settings.

### Session organization and orchestration

Plugins organize the [sessions defined in ADR 0002](../0002-char-runtime/README.md#sessions). The same session can appear in Activity, a project tree, a ticket and a review. Organizing it does not copy messages, transfer credentials or share model context. Validate parent relationships and reject cycles. Forking context is an explicit, separately authorized operation.

Expose stable session links, scoped events, addressed messages and durable shared boards. Orchestration plugins define delegation, routing, fan-out and coordination policies. The host enforces consent, provenance, delivery IDs, cancellation and execution limits. Carry only the payload authorized for the destination. A handoff cannot silently overwrite an unsent draft or inherit another agent's private context. [Session and routing example](examples/sessions.md)

Plugins can provide harness adapters, Model Context Protocol (MCP) servers and MCP Apps. A tool can present an interactive result inside a bounded region. A workspace extension registers persistent application behavior such as navigation or commands. Each requires its own grants. Displaying a tool result confers no right to rearrange the application.

### State and storage

| Lifetime | Interface | Ownership |
| --- | --- | --- |
| Component | React state and reducers | Temporary interaction state, reset on remount |
| Plugin and workspace | Persistent JSON store | Preferences and small records |
| Plugin and workspace | Private SQLite database | Indexed records, parameterized queries and versioned migrations |
| Shared application | Typed host services | Session references, relationships, commands and capabilities |
| Native worker | Worker-managed data | Local models, caches and indexes with explicit lifecycle and access rules |

Keep render functions free of writes. Group a synchronous plugin action's private storage changes into a transaction. Roll back failed actions and provide a recovery path. External effects require their own acknowledgment and retry semantics. Undoing a layout change cannot unsend a message or reverse a schema migration.

Provide versioned, scoped APIs through an injected context and typed hooks. Network, files, clocks, processes, notifications and agent execution are explicit capabilities. Long-running operations are asynchronous and cancellable. A plugin should be able to render from a fixture and test its actions with simulated service responses. [State and SQL examples](examples/react.md)

## How people change the application

The following are product requirements. Each route operates on the same registry and profile, so a change made one way remains understandable and reversible through the others.

| Route | Required experience |
| --- | --- |
| Direct manipulation | Right-click a control or region to hide, move, reorder, configure, select a provider, inspect its owner or restore its inherited value. Provide keyboard equivalents. |
| Settings and command palette | Search available controls, commands, shortcuts, providers, layouts and themes. Show active choices, their source, permissions and any organization policy. |
| Extensions | Discover, install, update, disable, remove, roll back and share plugins. Show what each contributes and what happens to saved data on removal. |
| Profiles | Switch, import, export and share complete experiences or just overrides. Preview the effective change and choose personal or workspace scope. |
| Customize with an agent | Start from a general customization chat or the exact control in question. Describe the desired result in ordinary language. |
| Developer tools | Open the relevant configuration or source, fork a single contribution, load a local package, watch edits, inspect events and performance, and test against the installed release. |
| Team distribution | Ship a signed host with a curated profile, pinned plugins and clearly identified policy constraints. Leave all unlocked choices available to the user. |

### Profiles preserve intent

Resolve shipped defaults, organization defaults, user preferences and trusted workspace preferences in that order. Enforce explicit organization locks across all layers. A checkout cannot grant itself permissions, install programs or silently change where private data is sent.

Persist differences keyed by contribution ID. Hiding one control or moving another leaves the rest of the layout open to future improvements. An explicit replacement of an entire region transfers responsibility for that region to its owner. Preserve unresolved overrides when an extension is missing, explain the fallback and allow users to remove the override. Restore removes the selected override and reveals the inherited value. Export excludes credentials, grants, private history and machine-specific secrets. [Upgrade example](examples/profile.md)

### Develop against the installed release

A developer can select a local plugin directory, inspect the active contract and loaded contributions, and try changes in a disposable profile or the current workspace. Save a script or replace a compiled executable to stage a new instance. Require the new instance to negotiate its API, initialize and produce a valid first view before switching. A failed edit leaves the prior instance available. A successful reload may reset component-local state. Preserve durable data and host-owned session state.

### The customization agent is a client of the public API

1. Inspect the selected component, owner, available extension points, effective settings and installed API version. Include only authorized context.
2. Prefer a setting, then a suitable installed contribution, then a small new contribution, provider, wrapper or replacement. Fork an entire feature only when the user needs that level of control.
3. Show the affected scope, behavior and additional permissions. Preview risky changes in an isolated profile with synthetic data. Apply reversible preferences directly when authorized. Require explicit consent for new capabilities, native execution and sensitive data transfers.
4. Validate the candidate, render it in the installed host, exercise its controls and inspect the result. Apply atomically, explain what changed and offer Undo. Leave the prior working version active on failure.

The agent can create a local override without editing the signed bundle or obtaining the host source tree. Its diagnostics must distinguish an invalid plugin from a failed agent request and preserve the user's request for retry.

## Execution, trust and distribution

Each package declares identity, version, required API range, entry points, contributions, activation triggers, permissions and storage version. Use one machine-readable contract to produce reference documentation, schemas, typed bindings, protocol fixtures and the agent's description of the installed application. Negotiate capabilities before activation. Keep compatible changes additive and ship migrations or clear incompatibility diagnostics for breaking changes.

Discover contributions from metadata and activate expensive workers on demand. Scope instances to the application, window, workspace or session as declared. On unload, withdraw contributions and release instance listeners, timers and outstanding requests. Durable subscriptions belong to the runtime. Pause delivery when a required plugin is unavailable. Ignore responses from replaced instances. Preserve drafts, selection, approvals and unrelated in-flight work across UI reloads. Drain or explicitly interrupt active harness or service work before replacing its owner.

Ship bundled defaults as signed resources. Install user packages and development overrides separately from the immutable host. Verify provenance and integrity, stage upgrades, retain a last-known-good version and support rollback. Keep a host-owned safe mode, plugin manager, stop action and recovery shell reachable without any optional plugin.

Process separation contains crashes. OS isolation and brokered capabilities govern access. Treat unrestricted native programs as trusted software with the user's privileges. Expose grants separately for metadata, content, draft changes, microphone, network destinations, file scopes, process execution and agent control. Broker credentials without exposing raw secrets. Review increased permissions on upgrade. Never silently substitute a service with different privacy or cost implications.

Contain slow or failed plugins with deadlines, cancellation, resource budgets and bounded restarts. Show a plain-language failure and actionable recovery beside the affected feature. Provide accessible, copyable **Details** with a stable failure ID, plugin and host versions, failed operation and condition, excluding secrets and private content.

### Performance contract

Run independently installed executable extensions and script workers out of process. Use versioned JSON-RPC over standard input and output for their local commands and events. Keep diagnostics on a separate stream. A long-lived worker can retain callbacks and subscriptions. A one-shot worker can answer a bounded request. Native programs depend on the protocol, so they can use their own toolchain and libraries without linking to the host's Rust types.

| Traffic | Transport and rules |
| --- | --- |
| Commands, view changes and events | Versioned bidirectional messages with correlation IDs, stable handles, cancellation, bounded queues and backpressure. Coalesce superseded changes and send incremental updates. |
| Large files, diffs, histories and query results | Keep data with its owner. Request visible ranges against a stable snapshot. Use bounded streams, scoped file handles or shared mappings for genuine bulk transfer. |
| Independently rendered graphics | Negotiate shared surfaces once. Exchange frame leases, readiness signals and input. Reuse a buffer only after the consumer releases it. |

Keep typing, scroll, drawing and token processing independent of plugin round trips. Budget frequent messages for the available frame time and measure high-percentile input latency, startup, memory, payload sizes, queue depth and dropped frames per plugin. Expose those measurements to users and developers.

## Consequences and acceptance

The team must maintain a public SDK, protocol compatibility, native component quality, conflict resolution and recovery as product features. Plugins that customize only one part inherit upstream improvements everywhere else. Plugins that own a workspace or renderer also own more of its accessibility, performance and upgrade burden.

A release should satisfy these end-to-end checks on the distributed host.

- **Shell substitution.** Start without a workspace window. Invoke a floating composer twice and dispatch two requests. Open Chat, inspect both sessions, close it during execution and summon the composer again. Preserve existing drafts and selection. Verify that replacing the shell leaves work running, stale callbacks are ignored and recovery remains reachable. Open a shared session through a supported phone slot and observe the same result.
- **Default and upgrade.** Start with no setup. Hide dictation, insert a ticket button, add provider icons and select ticket grouping. Upgrade to a version with a new default control. All four choices survive, the new control appears and restoring one choice leaves the others intact.
- **Substitution.** Install local live dictation. The existing button and shortcut both select it. Missing models, denied microphone access and provider failure preserve the draft and never send audio elsewhere.
- **Multiple surfaces.** Install two plugins that each declare `chat.new`. From a different workspace, invoke each through ⌘K and verify the correct handler runs. Hide one rail item and test its shortcut. Disable its package and verify the other command still works. Reinstall and verify saved placements resolve to the original owner.
- **Composition.** A third party can reproduce a bundled workspace using the published API. The same session appears in multiple views. Grouping, switching and nesting preserve its identity and privacy.
- **Customization.** An agent creates a functioning component from a contextual request. A developer edits it live, installs a separately compiled Rust workspace and adds a GPU panel beside chat. The signed host stays unchanged.
- **Resilience.** Test malformed updates, a hung worker, crashes, failed migrations, lost graphics surfaces and a profile with every optional plugin disabled. Recovery must remain accessible, including during an approval in the smallest supported window.
- **Incremental updates.** Rename one session in a large sidebar. Verify that only its title crosses the process boundary, the focused editor keeps its selection and a no-op render sends no patch.
- **Scale.** Browse a large repository diff, stream an answer and interact with a graphics panel. Verify that data movement follows visible changes, typing stays responsive and controls remain accessible with keyboard navigation, reduced motion and different window sizes.

The [example guide](examples/README.md) defines the illustrative SDK vocabulary used throughout this record.
