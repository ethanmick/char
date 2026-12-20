import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import vm from "node:vm";
const context = vm.createContext({});
vm.runInContext(readFileSync("dist/react.js", "utf8"), context);
const source = readFileSync("../../plugins/workspaces/chat/src/Conversation.tsx", "utf8");
const session = {id:"s"};
const items = [
  {id:"1", kind:"user", turn:"7"},
  {id:"2", kind:"tool", turn:"7", superseded:true},
  {id:"3", kind:"tool", turn:"7", tool:{read:true, hasOutput:true}},
  {id:"4", kind:"tool", turn:"7"},
  {id:"5", kind:"assistant", turn:"7"},
  {id:"6", kind:"tool", turn:"8"},
];
function view(src, plugins = [], profile = {}) {
  const step = context.Char.mount({entry:"View.tsx", modules:{"View.tsx":src}, plugins, profile}, "Region");
  const result = step({items, session});
  let op = result.find(op => op.type === "Conversation");
  if (op.session) {
    const changes = step({ histories: { [op.placement]: {session: op.session,items} } });
    op = changes.find(o => o.id === op.id && o.type === "Conversation");
  }
  return JSON.parse(JSON.stringify(op));
}
const standard = view(source);
assert.equal(standard.presentation.nativeTools, true);
assert.equal(standard.presentation.rows["2"], null);
assert.deepEqual(standard.presentation.rows["3"], {body: [{type: "ToolRow"}]});
assert.deepEqual(standard.presentation.rows["4"], {body: [{type: "ToolRow"}]});
for (const prop of ["rollup={() => true}", "groupBy={() => 'group'}", "filter={() => false}", "parts={{ToolCall: () => null}}"]) {
  const result = view(`import { Conversation } from "@char/ui"; export default () => <Conversation ${prop} />;`);
  assert.equal(result.presentation.nativeTools, false, prop);
}
assert.equal(standard.presentation.rows["5"].body[0].format, "markdown");
assert.equal(standard.presentation.rows["5"].body[1].type, "CopyMessage");
assert.equal(standard.session, undefined);
const custom = view(`
import React from "react";
import { Conversation, AssistantMessage, CopyMessage, Text, Column } from "@char/ui";
const Agent = props => <Column><CopyMessage/><AssistantMessage {...props} Actions={()=>null}/></Column>;
export default () => <Conversation session="x" format="plain" parts={{AssistantMessage:Agent}}
  groupBy={item => item.kind === "tool" ? "tools" : null}
  highlights={item => item.kind === "user" ? ["needle"] : []}/>;
`);
assert.equal(custom.session,"x");
const rows=custom.presentation.rows;
assert.equal(rows["1"].body[0].highlights[0],"needle");
assert.equal(rows["3"].header[0].label,"2 tool calls");
assert.equal(rows["4"].group,"3");
assert.equal(rows["5"].body[0].children[0].type,"CopyMessage");
assert.equal(rows["5"].body[0].children[1].format,"plain");
assert.equal(rows["6"].group,undefined);
const plugin = {id:"local.test",modules:{
  "agent.tsx":`import { PlainText } from "@char/ui"; export default PlainText;`,
  "filter.ts":`export default item => !item.tool?.read;`,
  "wrap.tsx":`import React from "react"; import {Text} from "@char/ui";
    export default ({ Inherited, ...props }) => <><Text>Assistant</Text><Inherited {...props}/></>;`
}, contributes:[
  {id:"agent",part:"conversation.assistantBody",entry:"agent.tsx"},
  {id:"wrap",part:"conversation.assistantMessage",mode:"wrap",entry:"wrap.tsx"},
  {id:"filter",slot:"conversation.filter",entry:"filter.ts"}
]};
assert.equal(view(source,[plugin]).presentation.nativeTools, false);
const installed=view(source,[plugin],{replace:{"conversation.assistantBody":"local.test#agent"}}).presentation.rows;
assert.equal(installed["3"],null);
assert.equal(installed["5"].body[0].text,"Assistant");
assert.equal(installed["5"].body[1].format,"plain");

const adjacent = context.Char.mount(`
import React from "react";
import { Conversation } from "@char/ui";
export default () => <Conversation groupBy={item => item.kind==="assistant"?"Agent":null}/>;
`, "Region")({session,items:[
  {kind:"assistant",id:"10",turn:"1"},
  {kind:"assistant",id:"11",turn:"1"},
  {kind:"assistant",id:"12",turn:"2"}
]}).find(op=>op.type==="Conversation").presentation.rows;
assert.equal(adjacent["10"].header[0].label,"Agent · 2");
assert.equal(adjacent["11"].group,"10");
assert.equal(adjacent["12"].group,undefined);
