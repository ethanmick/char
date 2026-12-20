import { components } from "./components.jsx";
import { create, React } from "./react.js";

import { registry, modules } from "./registry.jsx";
import { workspaceComponents } from "./workspace.jsx";
import { conversationComponents } from "./conversation.jsx";

// A mount owns one React root, its callbacks and its session subscriptions.
export function mount(source, rootType = "Sidebar") {
  const bundle =
    typeof source === "object"
      ? source
      : source.startsWith("\0char:")
        ? JSON.parse(source.slice(6))
        : { entry: "Main.tsx", modules: { "Main.tsx": source } };
  const host = registry(bundle);
  const selection = Symbol("selection");
  const listeners = new Map();
  let selected = null;
  function useSelected(id) {
    const subscribe = React.useCallback(
      (fn) => {
        if (!listeners.has(id)) listeners.set(id, new Set());
        const set = listeners.get(id);
        set.add(fn);
        return () => {
          if (set.delete(fn) && !set.size) listeners.delete(id);
        };
      },
      [id],
    );
    return React.useSyncExternalStore(subscribe, () => (id === selection ? selected : selected === id));
  }
  const { ui, State } = components(useSelected, host.ui);
  function useSelectedSession() {
    const props = React.useContext(State);
    const id = useSelected(selection);
    return props.session ?? byId.get(id) ?? null;
  }
  Object.assign(ui, host.ui, { useRegion: ui.useSidebar, useSelectedSession });
  Object.assign(ui, workspaceComponents(ui), conversationComponents(ui));
  host.install(ui);
  const Default = modules(bundle.modules, "@char/ui", ui)(bundle.entry);
  const Entry = host.ui.resolvePart(bundle.region ?? rootType, Default);
  const update = create(rootType);
  let mounted = false;
  let byId = new Map(),
    props = {
      sessions: [],
      hosts: [],
      choosing: false,
      archived: false,
      hasArchived: false,
      query: "",
      multi: false,
    };
  return function step({ selected: next = selected, upsert, order, click, range, preferences, ...changes }) {
    const refreshStore = preferences && host.restore(preferences);
    if (upsert) for (const s of upsert) byId.set(s.id, Object.freeze(s));
    if (order) byId = new Map(order.map((id) => [id, byId.get(id)]));
    if (order || upsert || "archived" in changes) {
      const archived = changes.archived ?? props.archived;
      const rows = [...byId.values()];
      changes.hasArchived = rows.some((s) => s.archived);
      changes.sessions = Object.freeze(rows.filter((s) => !!s.archived === archived));
    }
    let element;
    if (Object.keys(changes).length || !mounted) {
      mounted = true;
      props = { ...props, ...changes };
      const view = React.createElement(Entry, props);
      element = React.createElement(
        State.Provider,
        { value: props },
        rootType === "Sidebar" ? view : React.createElement(rootType, null, view),
      );
    }
    return host.finish(
      update(
        element,
        click,
        range,
        () => {
          refreshStore?.();
          if (next === selected) return;
          const old = selected;
          selected = next;
          for (const id of [old, next, selection]) listeners.get(id)?.forEach((fn) => fn());
        },
        host.action,
      ),
    );
  };
}

// One isolated interpreter per mounted contribution. The caller supplies only
// the owning plugin's state and routes at most one intent per native tap.
export function mountSetup(source) {
  const { Row, Column, Text, Button } = components(() => false).ui;
  const Entry = modules({ "Setup.tsx": source }, "@char/ios", {
    Row,
    Column,
    Text,
    Button,
    Toggle: "Toggle",
    Picker: "Picker",
  })("Setup.tsx");
  const update = create("View");
  let value,
    dispatching = false;
  function configure(next) {
    if (!dispatching || value !== undefined || typeof next !== "string") throw Error("Invalid action");
    value = next;
  }
  return (data) => {
    const { props, click } = JSON.parse(data);
    value = undefined;
    dispatching = !!click;
    try {
      const element =
        props && React.createElement("View", null, React.createElement(Entry, { ...props, configure }));
      const tree = update(element, click, null, () => {});
      return JSON.stringify({ tree, configure: value });
    } finally {
      dispatching = false;
    }
  };
}
