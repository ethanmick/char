// Measure the shipped worker over its real pipes. No Rune layout or painting.
import assert from "node:assert/strict";
import { spawn } from "node:child_process";
import { readFileSync } from "node:fs";
import { createInterface } from "node:readline";
import { performance } from "node:perf_hooks";

const exe = process.argv[2];
const source = readFileSync(new URL("../../plugins/workspaces/chat/src/Sidebar.tsx", import.meta.url), "utf8");
const start = performance.now();
const child = spawn(exe, ["--sidebar-worker"], { stdio: ["pipe", "pipe", "inherit"] });
const replies = createInterface({ input: child.stdout })[Symbol.asyncIterator]();

async function exchange(data) {
  const before = performance.now();
  child.stdin.write(JSON.stringify(data) + "\n");
  const { value, done } = await replies.next();
  assert(!done, "Worker closed before replying");
  return { ms: performance.now() - before, bytes: Buffer.byteLength(value) + 1, value };
}

async function sample(label, change, expected) {
  const times = [];
  let largest = 0;
  for (let i = 0; i < 40; i++) {
    const { value, bytes, ms } = await exchange(change(i));
    assert.deepEqual(JSON.parse(value).map(x => x.op), expected);
    times.push(ms);
    largest = Math.max(largest, bytes);
  }
  times.sort((a,b) => a-b);
  console.log(label, "p50", ((times[19]+times[20])/2).toFixed(2), "ms, p95",
    times[37].toFixed(2), "ms, largest reply", largest, "bytes");
}

try {
  assert.equal((await exchange(source)).value, "ready");
  console.log("Worker startup and TSX compile", (performance.now()-start).toFixed(2), "ms");
  const host = { id: "local", online: true, name: "Mac", state: "online" };
  const rows = Array.from({ length: 1000 }, (_, i) => ({
    id: "00000000-0000-0000-0000-000000000001-" + i, title: "Chat " + i,
    host: host.id, workspace: "Project", activity: "idle", unread: false, matchesDraft: false,
  }));
  const mount = await exchange({ hosts: [host], selected: rows[0].id, upsert: rows, order: rows.map(s => s.id) });
  assert.equal(JSON.parse(mount.value).filter(o => o.type === "SessionRow").length, rows.length);
  console.log("Mount 1,000 rows", mount.ms.toFixed(2), "ms,", mount.bytes, "bytes");
  await sample("Select", i => ({ selected: rows[i+1].id }), ["props","props"]);
  await sample("Rename", i => ({ upsert: [{ ...rows[500], title: "Title " + i }] }), ["text"]);
} finally {
  child.stdin.end();
  child.kill();
}
