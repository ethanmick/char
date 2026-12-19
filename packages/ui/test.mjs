// Test the same minified renderer that ships, without Node or DOM globals.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import vm from "node:vm";

const context = vm.createContext({});
vm.runInContext(readFileSync("dist/react.js", "utf8"), context);
const mount = file => context.Char.mount(readFileSync(file, "utf8"));
const step = mount("../../plugins/workspaces/chat/src/Sidebar.tsx");
const sessions = Array.from({ length: 1000 }, (_, i) => ({
  id: String(i), title: "Chat " + i, host: "h", workspace: "Project", activity: "idle", unread: false,
}));
const data = { hosts: [{ id: "h", name: "Mac", online: true, state: "online" }],
  upsert: sessions, selected: "0", order: sessions.map(s => s.id) };
const initial = step(data);
const rows = initial.filter(op => op.type === "SessionRow");
assert.equal(rows.length, sessions.length);
const plain = value => JSON.parse(JSON.stringify(value));
assert.deepEqual(plain(step({ upsert: [{ ...sessions[700], title: "Renamed" }] })),
  [{ op: "text", id: rows[700].id, text: "Renamed" }]);
assert.equal(step({ query: "" }).length, 0);
const selection = step({ selected: "999" });
assert.deepEqual(plain(selection.map(op => [op.op, op.id, op.active])),
  [["props", rows[0].id, false], ["props", rows[999].id, true]]);
const order = data.order.slice();
order.push(order.shift());
const move = step({ order });
assert.equal(move.length, 1);
assert.equal(move[0].op, "move");
assert.equal(move[0].id, rows[0].id);
assert.equal(move[0].index, 999);
assert.equal(step({ upsert: [{ ...sessions[12], activity: "review" }] }).length, 1);
assert.equal(step({ query: "renamed" }).filter(op => op.op === "remove").length, 999);
assert.equal(step({ query: "RENAMED" }).length, 0);

const grouped = mount("Grouped.tsx");
const ops = grouped({ ...data, upsert: [{ ...sessions[0], activity: "review" }, sessions[1]], order: ["0","1"] });
assert.ok(ops.some(o => o.text === "Awaiting approval"));
const button = ops.find(o => o.type === "Button");
const hide = grouped({ click: button.id });
assert.ok(hide.some(o => o.op === "text" && o.text === "Show workspaces"));
assert.ok(grouped({ click: button.id }).some(o => o.text === "Project"));

// Moving keyed children keeps callbacks and hook state with their own row.
const flip = context.Char.mount(`
  import React, { useState } from "react";
  import { Button, Sidebar } from "@char/ui";
  function Switch({ id }) {
    const [on, set] = useState(false);
    return <Button onClick={() => set(!on)}>{id + (on ? " on" : " off")}</Button>;
  }
  export default function App({ sessions }) {
    return <Sidebar>{sessions.map(s => <Switch key={s.id} id={s.id} />)}</Sidebar>;
  }`);
const first = flip({upsert:sessions.slice(0,2)}).find(o=>o.text==="0 off");
assert.equal(flip({click:first.id})[0].text, "0 on");
assert.equal(flip({order:["1","0"]})[0].op, "move");
assert.equal(flip({click:first.id})[0].text, "0 off");
console.log("1,000 sessions: rename, selection, move, search, no-op and keyed callbacks passed");

// Both bundled layouts respect the native archive selection, even if the
// current session is being moved between the two lists during an update.
for (const file of ["../../plugins/workspaces/chat/src/Sidebar.tsx", "Grouped.tsx"]) {
  const render = mount(file);
  const initial = render({
    hosts: data.hosts, selected: "0",
    upsert: [sessions[0], { ...sessions[1], archived: true }],
  });
  assert.ok(initial.some(op => op.type === "ArchiveFilter"));
  assert.deepEqual(plain(initial.filter(op => op.type === "SessionRow").map(op => op.target)), ["0"]);
  const archived = render({ archived: true });
  assert.deepEqual(plain(archived.filter(op => op.type === "SessionRow").map(op => op.target)), ["1"]);
  const restored = render({ archived: false, upsert: [sessions[1]] });
  assert.ok(restored.some(op => op.op === "remove" && op.id === initial.find(n => n.type === "ArchiveFilter").id));
}
