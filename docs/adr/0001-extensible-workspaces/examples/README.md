# Minimal extension examples

[Back to the architecture decision](../README.md)

These examples describe the target public contract. Names such as `@host/ui` and `@host/sdk` are vendor-neutral placeholders. The examples specify the interface a conforming host should expose. The native example includes a runnable wire-level peer. The graphics example describes the part a renderer supplies once the platform adapter is available.

| Goal | Start here |
| --- | --- |
| Add a rail workspace, sidebar, palette item and shortcut from one package | [One command across surfaces](composition.md) |
| Change an inherited toolbar without maintaining a copy | [Profile patch](profile.md) |
| Add a button, decorate a row, group by ticket or wrap a component | [Composition](composition.md) |
| Use hooks, saved preferences, SQL and shared native views | [JavaScript, JSX and TSX](react.md) |
| Switch between cloud and local speech recognition | [Dictation provider](dictation.md) |
| Discover a harness session and route a result | [Sessions and handoffs](sessions.md) |
| Build an independently installed Rust workspace | [Native executable](native.md) |
| Render a custom scene beside a chat | [Shared graphics surface](surface.md) |

## Common package shape

A publisher supplies a manifest and the files it references. This example registers a typed workspace. A configuration-only profile needs no executable entry.

```json
{
  "id": "org.example.team.review",
  "version": "1.0.0",
  "requires": { "hostApi": "^1.0" },
  "entries": [
    { "id": "review", "runtime": "react", "path": "review.tsx" }
  ],
  "contributes": [
    { "id": "workspace", "slot": "navigation.rail",
      "title": "Review", "entry": "review", "activate": "onOpen" }
  ],
  "permissions": ["sessions.metadata", "storage.private"],
  "storageVersion": 1
}
```

The manifest declares local contribution IDs. For example, the host registers `workspace` as `org.example.team.review#workspace`. Entry IDs identify implementation files within the package.

The host checks compatibility, identity, file integrity and requested grants. It resolves the slot before loading the entry. A React entry exports a root component. A command entry exports its handler. A service that registers contributions at runtime exports an activation function. Both receive scoped host interfaces. Registrations belong to that activation and are disposed together. Native and surface entries identify executables for supported platforms.

For each example, use a fresh preview profile, grant only the capabilities the example requires and try its verification step. Install the same package and profile overrides in the everyday workspace after review.
