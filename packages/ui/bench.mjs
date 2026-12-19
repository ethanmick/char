// Measure the shipped worker over its real pipes. No Rune layout or painting.
import assert from "node:assert/strict";
import { spawn } from "node:child_process";
import { readFileSync } from "node:fs";
import { createInterface } from "node:readline";
import { performance } from "node:perf_hooks";
import { decoratedSidebar, visibleRows } from "./bench-fixtures.mjs";

const exe = process.argv[2];
const sizes = process.argv.slice(3).map(Number);
if (!sizes.length) sizes.push(1000);
const bundled = readFileSync(new URL("../../plugins/workspaces/chat/src/Sidebar.tsx", import.meta.url), "utf8");

async function benchmark(layout, source, rows, host) {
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

  async function sample(change, expected) {
    const times = [];
    let largest = 0;
    for (let i = 0; i < 40; i++) {
      const { value, bytes, ms } = await exchange(change(i));
      assert.deepEqual(JSON.parse(value).map(x => x.op), expected);
      times.push(ms);
      largest = Math.max(largest, bytes);
    }
    times.sort((a,b) => a-b);
    return { p50: (times[19] + times[20]) / 2, p95: times[37], bytes: largest };
  }

  try {
    assert.equal((await exchange(source)).value, "ready");
    const startup = performance.now() - start;
    const mount = await exchange({ hosts: [host], selected: rows[0].id, upsert: rows, order: rows.map(s => s.id) });
    const ops = JSON.parse(mount.value);
    const count = (layout === "bundled" || layout === "fixed-range") ? Math.min(rows.length, visibleRows) : rows.length;
    assert.equal(ops.filter(o => o.command === "select").length, count);
    const nodes = ops.filter(o => o.op === "create").length;
    // Exercise the same visible target in every layout.
    const visible = Math.min(rows.length, visibleRows);
    const select = await sample(i => ({ selected: rows[(i+1) % visible].id }), ["props","props"]);
    const row = rows[Math.floor(visible / 2)];
    const rename = await sample(i => ({ upsert: [{ ...row, title: "Title " + i }] }), ["text"]);
    return { layout, sessions: rows.length, startup, mount: mount.ms, nodes, bytes: mount.bytes, select, rename };
  } finally {
    child.stdin.end();
    child.kill();
  }
}

const host = { id: "local", online: true, name: "Mac", state: "online" };
const layouts = [
  ["bundled", bundled],
  ["composed", decoratedSidebar()],
  ["memoized", decoratedSidebar({ memoized: true })],
  ["fixed-range", decoratedSidebar({ memoized: true, windowed: true })],
];
for (const size of sizes) {
  assert(Number.isSafeInteger(size) && size >= 2, "Each size must be an integer of at least two sessions");
  const rows = Array.from({ length: size }, (_, i) => ({
    id: "00000000-0000-0000-0000-000000000001-" + i, title: "Chat " + i,
    host: host.id, workspace: "Project", activity: "idle", unread: false, matchesDraft: false, archived: false,
  }));
  for (const [name, source] of layouts) {
    const result = await benchmark(name, source, rows, host);
    if (process.env.CHAR_BENCH_JSON === "1") {
      console.log(JSON.stringify(result));
      continue;
    }
    console.log(`${name} (${size} sessions) startup ${result.startup.toFixed(2)} ms, mount ${result.mount.toFixed(2)} ms, ${result.nodes} nodes, ${result.bytes} bytes`);
    for (const action of ["select", "rename"]) {
      const { p50, p95, bytes } = result[action];
      console.log(`  ${action} p50 ${p50.toFixed(2)} ms, p95 ${p95.toFixed(2)} ms, largest reply ${bytes} bytes`);
    }
  }
}
