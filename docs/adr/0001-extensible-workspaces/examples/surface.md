# A custom-rendered surface

[Architecture decision](../README.md) · [All examples](README.md)

A graphics package can expose the same scene in a rail workspace and beside a conversation. The platform adapter creates a pool of shareable textures. The host composites the leased image into a region while it continues to render the surrounding native interface.

```json
{
  "id": "org.example.team.activity",
  "version": "1.0.0",
  "requires": { "hostApi": "^1.0" },
  "entries": [
    { "id": "scene", "runtime": "surface", "path": "bin/activity" }
  ],
  "contributes": [
    { "id": "map", "slot": "navigation.rail",
      "title": "Activity", "entry": "scene", "activate": "onOpen" },
    { "id": "panel", "slot": "session.side-panel",
      "title": "Activity", "entry": "scene", "activate": "onOpen" }
  ],
  "permissions": ["native.execute", "graphics.surface", "sessions.status"]
}
```

## Render loop

The following pseudocode shows the renderer's responsibility. The graphics adapter supplies the platform-specific device, resource handles and synchronization. No transcript is required.

```text
on mount(region, size, scale):
    pool = graphics.allocateSharedTextures(size, scale, count = 3)
    host.publishPool(region, pool.handles)

on statusChanged(session, status):
    scene.update(session, status)
    host.invalidate(region)

on input(event):
    scene.apply(event)
    host.invalidate(region)

on frame(lease, time):
    texture = pool.texture(lease.slot)
    ready = graphics.draw(scene, texture, time)
    host.present(lease, ready)

on release(lease):
    pool.allowReuse(lease.slot)
```

Compile the renderer executable and shaders against the platform graphics adapter. Package the executable, resources and manifest, then sign and install them together. Negotiate supported formats before first use. Use an authenticated local channel to transfer native handles. On macOS, IOSurface and Metal can implement this path. Keep OS-specific handle types out of the public view description.

The host waits for producer readiness before sampling. It returns a lease after its own GPU use ends. Skip obsolete frames when no slot is free. On resize, retire the old pool only after its leases return. Pause invisible views and respect reduced motion.

Custom drawing also transfers responsibility for keyboard operation, accessible descriptions and hit testing. Supply a native summary or equivalent controls for people who cannot use the scene. The host retains focus transfer, safe exit and recovery.

**Verify** by opening the same scene in both positions, resizing during activity, pausing it and terminating the renderer. Input, Stop and approval controls must remain usable. A failed renderer offers Retry without interrupting the conversation.
