import { components } from "./components.jsx";
import { transform } from "sucrase";
import { create, React } from "./react.js";

// A mount owns one React root, its callbacks and its session subscriptions.
function load(source, name, ui) {
  let code;
  try {
    code = transform(source, {
      transforms: ["typescript", "jsx", "imports"], production: true, jsxRuntime: "classic",
    }).code;
  } catch {
    throw Error("Invalid TSX");
  }
  const modules = { react: { ...React, default: React, __esModule: true }, [name]: ui };
  const require = id => {
    if (!Object.hasOwn(modules, id)) throw Error("Unknown module");
    return modules[id];
  };
  const exports = {};
  new Function("exports", "require", "React", "'use strict';\n" + code)(exports, require, React);
  if (typeof exports.default !== "function") throw Error("Missing default export");
  return exports.default;
}

export function mount(source) {
  const listeners = new Map();
  let selected = null;
  function useSelected(id) {
    const subscribe = React.useCallback(fn => {
      if (!listeners.has(id)) listeners.set(id, new Set());
      const set = listeners.get(id);
      set.add(fn);
      return () => { if (set.delete(fn) && !set.size) listeners.delete(id); };
    }, [id]);
    return React.useSyncExternalStore(subscribe, () => selected === id);
  }
  const { ui, State } = components(useSelected);
  const Entry = load(source, "@char/ui", ui);
  const update = create();
  let byId = new Map(), props = { sessions: [], hosts: [], choosing: false, archived: false, hasArchived: false, query: "", multi: false };
  return function step({ selected: next = selected, upsert, order, click, range, ...changes }) {
    if (upsert) for (const s of upsert) byId.set(s.id, Object.freeze(s));
    if (order) byId = new Map(order.map(id => [id, byId.get(id)]));
    if (order || upsert || "archived" in changes) {
      const archived = changes.archived ?? props.archived;
      const rows = [...byId.values()];
      changes.hasArchived = rows.some(s => s.archived);
      changes.sessions = Object.freeze(rows.filter(s => !!s.archived === archived));
    }
    let element;
    if (Object.keys(changes).length) {
      props = { ...props, ...changes };
      element = React.createElement(State.Provider, { value: props }, React.createElement(Entry, props));
    }
    return update(element, click, range, () => {
      if (next === selected) return;
      const old = selected;
      selected = next;
      for (const id of [old, next]) listeners.get(id)?.forEach(fn => fn());
    });
  };
}

// One isolated interpreter per mounted contribution. The caller supplies only
// the owning plugin's state and routes at most one intent per native tap.
export function mountSetup(source) {
  const { Row, Column, Text, Button } = components(() => false).ui;
  const Entry = load(source, "@char/ios", { Row, Column, Text, Button, Toggle: "Toggle", Picker: "Picker" });
  const update = create("View");
  let value, dispatching = false;
  function configure(next) {
    if (!dispatching || value !== undefined || typeof next !== "string") throw Error("Invalid action");
    value = next;
  }
  return data => {
    const { props, click } = JSON.parse(data);
    value = undefined;
    dispatching = !!click;
    try {
      const element = props && React.createElement("View", null, React.createElement(Entry, { ...props, configure }));
      const tree = update(element, click, null, () => {});
      return JSON.stringify({ tree, configure: value });
    } finally {
      dispatching = false;
    }
  };
}
