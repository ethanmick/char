// Test the same minified renderer that ships, without Node or DOM globals.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import vm from "node:vm";
import { decoratedSidebar, visibleRows } from "./bench-fixtures.mjs";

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
const entries = ops => ops.filter(op => op.command === "select");
const rows = entries(initial);
const scroll = initial.find(op => op.type === "ScrollView");
assert.equal(rows.length, visibleRows);
assert.equal(scroll.rowHeight, 38);
const plain = value => JSON.parse(JSON.stringify(value));
const title = initial.find(op => op.type === "Text" && op.target === "10");
assert.deepEqual(plain(step({ upsert: [{ ...sessions[10], title: "Renamed" }] })),
  [{ op: "text", id: title.id, text: "Renamed" }]);
assert.equal(step({ query: "" }).length, 0);
const selection = step({ selected: "59" });
assert.deepEqual(plain(selection.map(op => [op.op, op.id, op.active])),
  [["props", rows[0].id, false], ["props", rows[59].id, true]]);
const order = data.order.slice();
order.splice(59, 0, order.shift());
const move = step({ order });
assert.equal(move.length, 1);
assert.equal(move[0].op, "move");
assert.equal(move[0].index, 60); // The first child reserves the space above the range.
assert.ok(step({ upsert: [{ ...sessions[12], activity: "review" }] }).some(o => o.text === "Review"));
assert.equal(step({ upsert: [{ ...sessions[700], title: "Far away" }] }).length, 0);
const scrollTo = start => step({ range: { id: scroll.id, start, count: visibleRows } });
assert.equal(entries(scrollTo(12)).length, 12);
const jumped = scrollTo(684);
assert.equal(entries(jumped).length, visibleRows);
assert.ok(jumped.some(o => o.text === "Far away"));
assert.equal(entries(scrollTo(996)).at(-1).target, "999");
assert.ok(step({ query: "renamed" }).some(o => o.text === "Renamed"));
assert.equal(step({ query: "RENAMED" }).length, 0);

// A profile can replace or wrap one piece without copying the sidebar.
const partial = context.Char.mount(`
  import React from "react";
  import { ChatSidebar, SessionRow, Text, Row, Icon } from "@char/ui";
  function Leading() { return <Icon name="branch" />; }
  function Footer() { return <Row><Text>Custom footer</Text></Row>; }
  function Entry(props) { return <SessionRow {...props} subtitle={<Text>Subtitle</Text>} />; }
  export default props => <ChatSidebar {...props} rowHeight={50} parts={{ Leading, Footer, SessionRow: Entry }} />;`);
const custom = partial(data);
assert.equal(custom.filter(o => o.icon === "branch").length, visibleRows);
assert.equal(custom.filter(o => o.text === "Subtitle").length, visibleRows);
assert.ok(custom.some(o => o.text === "Custom footer"));
assert.ok(custom.some(o => o.command === "new"));
assert.equal(custom.filter(o => o.type === "SearchInput").length, 1);
assert.equal(partial({ upsert: [{ ...sessions[30], title: "Only this" }] }).length, 1);

// Small patches can hide a full React rerender. Count the workspace reads
// inside each decoration, independent of machine speed and worker startup.
function measureDecorations(memoized) {
  const render = context.Char.mount(decoratedSidebar({ memoized }));
  const reads = [];
  const tracked = session => ({
    ...session,
    get workspace() {
      reads.push(session.id);
      return session.workspace;
    },
  });
  const initial = render({ ...data, upsert: sessions.map(tracked) });
  assert.equal(reads.length, sessions.length);
  reads.length = 0;
  const select = render({ selected: "999" });
  assert.equal(reads.length, 0);
  const rename = render({ upsert: [tracked({ ...sessions[700], title: "Renamed" })] });
  assert.deepEqual(plain(rename.map(op => op.op)), ["text"]);
  assert.deepEqual(reads, memoized ? ["700"] : data.order);
  return plain({ initial, select, rename });
}
assert.deepEqual(measureDecorations(true), measureDecorations(false));

const range = context.Char.mount(decoratedSidebar({ memoized: true, windowed: true }));
const mounted = range(data);
assert.equal(entries(mounted).length, visibleRows);
assert.equal(range({ upsert: [{ ...sessions[700], title: "Offscreen" }] }).length, 0);
const visible = range({ upsert: [{ ...sessions[10], title: "Visible" }] });
assert.deepEqual(plain(visible.map(op => op.op)), ["text"]);

const grouped = mount("Grouped.tsx");
const ops = grouped({ ...data, upsert: [{ ...sessions[0], activity: "review" }, sessions[1]], order: ["0","1"] });
assert.ok(ops.some(o => o.text === "Awaiting approval"));
const button = ops.find(o => o.type === "Pressable" && !o.command);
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
const first = flip({upsert:sessions.slice(0,2)}).find(o=>o.label==="0 off");
assert.equal(flip({click:first.id}).find(o=>o.op==="text").text, "0 on");
assert.equal(flip({order:["1","0"]})[0].op, "move");
assert.equal(flip({click:first.id}).find(o=>o.op==="text").text, "0 off");

// The native sidebar removes archived sessions from the order. Both layouts
// must drop the selected row and keep the remaining chats searchable.
for (const file of ["../../plugins/workspaces/chat/src/Sidebar.tsx", "Grouped.tsx"]) {
  const render = mount(file);
  const initial = render({ hosts: data.hosts, selected: "0", upsert: sessions.slice(0, 2) });
  assert.deepEqual(plain(entries(initial).map(op => op.target)), ["0", "1"]);
  const removed = render({ order: ["1"] });
  assert.ok(removed.some(op => op.op === "remove"));
  render({ query: "Chat 0" });
  assert.deepEqual(plain(entries(render({ query: "" })).map(op => op.target)), ["1"]);
}
// A failed reopen can leave Welcome with no current session. Only offer
// actions the remaining host can actually perform.
const welcome = context.Char.mount(
  readFileSync("../../plugins/workspaces/chat/src/Welcome.tsx", "utf8"), "Region",
);
const stopped = welcome({ session: null, host: data.hosts[0], canCreate: false, state: "stopped", hasError: true });
assert.ok(!stopped.some(op => op.command === "new"));
assert.ok(welcome({ hasError: false }).some(op => op.text?.includes("Reopen Char")));
assert.ok(welcome({ state: "offline" }).some(op => op.command === "retry" && op.target === "h"));
assert.ok(welcome({ state: "empty", canCreate: true }).some(op => op.command === "new"));
console.log("1,000 sessions: composition, rename, selection, move, search, no-op, callbacks and archive passed");
