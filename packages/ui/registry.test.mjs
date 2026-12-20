import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import vm from "node:vm";

const context = vm.createContext({});
vm.runInContext(readFileSync("dist/react.js", "utf8"), context);
const plain = value => JSON.parse(JSON.stringify(value));
const row = (id, project, recent) => ({
  id, project, recent, projectName:project, host:"one", workspace:"worktree-" + id,
  title:"Chat " + id, activity:"idle",
});
const sessions = [row("a","Alpha",3), row("b","Beta",2), row("c","Alpha",1)];
const data = { upsert:sessions, hosts:[{ id:"one", online:true }], selected:"a" };
const selected = ops => plain(ops.filter(o => o.command === "select").map(o => o.target));
const labels = ops => plain(ops.filter(o => o.label).map(o => o.label));
const source = `
  import React from "react";
  import {ChatSidebar} from "@char/ui";
  import {order} from "./logic";
  export default props => <ChatSidebar {...props} groupBy="project" sortBy={order}
    pinnable filter={row => row.activity !== "review"}/>;
`;
const manifest = { region:"Sidebar", entry:"Sidebar.tsx",
  modules:{"Sidebar.tsx":source,"logic.ts":'export const order = "recent";'} };
const mount = options => context.Char.mount("\0char:" + JSON.stringify({ ...manifest, ...options }));
const grouped = mount({});
const first = grouped(data);
assert.deepEqual(selected(first), ["a","c","b"]);
const collapse = first.find(op => op.label === "Collapse Alpha");
const collapsed = grouped({click:collapse.id}).find(op => op.op === "store");
assert.deepEqual(plain(collapsed.changes),{"local.chat#sidebar.collapsed":["group-Alpha"]});
assert.deepEqual(selected(mount({})({...data, preferences:collapsed.changes})),["b"]);
assert.deepEqual(selected(mount({})({...data, upsert:[sessions[0],{ ...sessions[1],activity:"review" },sessions[2]]})),["a","c"]);
const pins = mount({});
const pin = pins(data).find(op => op.label === "Pin Chat b");
const pinned = pins({click:pin.id}).find(op => op.op === "store");
assert.deepEqual(selected(mount({})({...data,preferences:pinned.changes})), ["b","a","c"]);
const cyclic = context.Char.mount(`
  import { ChatSidebar } from "@char/ui";
  export default props => <ChatSidebar {...props} parentOf={s => s.id === "b" ? "a" : "b"}/>;
`);
assert.deepEqual(selected(cyclic(data)),["a","b","c"]);

function plugin(id) {
  return {id, commands:[{id:"start",title:id,command:"new"}], contributes:[
    {id:"start-here",slot:"sidebar.actions",command:"start"},
    {id:"wrap",part:"sidebar.Footer",entry:"wrap.tsx",mode:"wrap"},
    {id:"replace",part:"sidebar.Footer",entry:"replacement.tsx"}
  ], modules:{
    "wrap.tsx":`import {Text} from "@char/ui";
      export default ({Inherited,...props}) => <><Text>${id}</Text><Inherited {...props}/></>;`,
    "replacement.tsx":`import {Button,useStore} from "@char/ui";
      export default () => {
        const [n,set] = useStore("touches",0);
        return <Button onClick={() => set(old => old+1)}>{"${id} " + n}</Button>;
      };`
  }};
}
const a = plugin("org.a"), b = plugin("org.b");
const plugins = [b,a];
const profile = {replace:{"sidebar.Footer":"org.a#replace"}};
const render = mount({plugins, profile});
const initial = render(data);
assert.deepEqual(labels(initial).slice(0,3),["New chat","org.a","org.b"]);
assert.deepEqual(plain(initial.filter(op => op.text?.startsWith("org.")).map(op=>op.text)),
  ["org.a","org.b","org.a","org.b","org.a 0"]);
const touched = render({click:initial.find(op => op.label === "org.a 0").id});
assert.deepEqual(plain(touched.find(op=>op.op==="store").changes),{"org.a#touches":1});
assert.ok(labels(touched).includes("org.a 1"));
const reordered = mount({plugins, profile:{place:[{id:"org.b#start-here",before:"org.a#start-here"}]}})(data);
assert.deepEqual(labels(reordered).slice(0,3),["New chat","org.b","org.a"]);
assert.deepEqual(labels(mount({plugins, profile:{hide:["org.a#start-here"]}})(data)).slice(0,3),
  ["New chat","org.b","Collapse Alpha"]);
assert.ok(mount({plugins:[b],profile})(data).some(op => op.text === "Char"));
assert.throws(() => mount({modules:{"Sidebar.tsx":'import Outside from "../secret"; export default Outside;'}}),
  /Unknown module/);
assert.throws(() => mount({modules:{"Sidebar.tsx":'import {useStore} from "@char\/ui"; export default () => useStore("bad",0)[1](1);'}})(data),
  /Invalid preference action/);
console.log("UI registry: project groups, pins, local imports, preferences, wrappers, ordering and command ownership passed");

// Chat must render a runtime's harness choices without installing the harness's UI.
const composer = readFileSync("../../plugins/workspaces/chat/src/Composer.tsx", "utf8");
const freehandSource = file => readFileSync("../../plugins/harnesses/freehand/ui/" + file, "utf8");
const freehand = JSON.parse(freehandSource("plugin.json"));
freehand.modules = Object.fromEntries(freehand.contributes.map(({entry}) => [entry, freehandSource(entry)]));
const current = {
  harnessId:"local.freehand#harness", harness:"Freehand", freehandSettings:true,
  billing:"ChatGPT plan", connected:true,
};
function controls(session, plugins) {
  const render = context.Char.mount({
    region:"Composer", entry:"Composer.tsx", modules:{"Composer.tsx":composer}, plugins,
  }, "Region");
  const ops = render({state:"ready", width:720, folder:"Sample", session});
  return {
    row:ops.some(op => op.control === "freehand-settings"),
    menu:plain(ops.find(op => op.control === "harness")?.options ?? []),
  };
}
const choices = [["org.sample#harness","Sample"], [current.harnessId,current.harness]];
const draft = {...current, chooseHarness:true, harnessChoices:choices};
assert.deepEqual(controls(draft, []), {row:false, menu:choices});
assert.deepEqual(controls({...draft, freehandSettings:false}, [freehand]), {row:false, menu:choices});
assert.deepEqual(controls(current, [freehand]), {
  row:true, menu:[["settings","Freehand settings…"],["usage","Manage usage…"]],
});
assert.deepEqual(controls({...current, billing:"API credits"}, [freehand]), {
  row:true, menu:[["settings","Freehand settings…"]],
});
