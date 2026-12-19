import { transform } from "sucrase";
import { create, React } from "./react.js";

// A mount owns one React root, its callbacks and its session subscriptions.
export function mount(source) {
  let code;
  try {
    code = transform(source, {
      transforms: ["typescript", "jsx", "imports"], production: true, jsxRuntime: "classic",
    }).code;
  } catch {
    throw Error("Invalid TSX");
  }
  const listeners = new Map();
  let selected = null;
  const SessionRow = React.memo(function SessionRow({ session, disabled }) {
    const id = session.id;
    const subscribe = React.useCallback(fn => {
      if (!listeners.has(id)) listeners.set(id, new Set());
      const set = listeners.get(id);
      set.add(fn);
      return () => { if (set.delete(fn) && !set.size) listeners.delete(id); };
    }, [id]);
    const active = React.useSyncExternalStore(subscribe, () => selected === id);
    return React.createElement("SessionRow", { session, active, disabled });
  });
  const tags = ["Sidebar", "NewChat", "SearchField", "ArchiveFilter", "WorkspacePicker", "ScrollView",
    "Footer", "Row", "Column", "HostRow", "Button", "Text", "Icon"];
  const ui = { ...Object.fromEntries(tags.map(t => [t, t])), SessionRow };
  const modules = { react: { ...React, default: React, __esModule: true }, "@char/ui": ui };
  const require = id => {
    if (!Object.hasOwn(modules, id)) throw Error("Unknown module");
    return modules[id];
  };
  const exports = {};
  new Function("exports", "require", "React", "'use strict';\n" + code)(exports, require, React);
  if (typeof exports.default !== "function") throw Error("Missing default export");

  const update = create();
  let byId = new Map(), props = { sessions: [], hosts: [], choosing: false, archived: false, hasArchived: false, query: "", multi: false };
  return function step({ selected: next = selected, upsert, order, click, ...changes }) {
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
      element = React.createElement(exports.default, props);
    }
    return update(element, click, () => {
      if (next === selected) return;
      const old = selected;
      selected = next;
      for (const id of [old, next]) listeners.get(id)?.forEach(fn => fn());
    });
  };
}
