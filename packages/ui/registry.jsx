import React from "react";
import { transform } from "sucrase";

// No ambient require: the supervisor supplied one closed, package-local graph.
export function modules(files, name, ui) {
  const loaded = new Map();
  const react = { ...React, default: React, __esModule: true };
  function load(path) {
    const parts = [];
    for (const p of path.split("/")) {
      if (p === "..") {
        if (!parts.pop()) throw Error("Unknown module");
      } else if (p !== "." && p) parts.push(p);
    }
    const key = parts.join("/");
    const file = ["", ".tsx", ".ts", ".jsx", ".js"]
      .map((ext) => key + ext)
      .find((candidate) => Object.hasOwn(files, candidate));
    if (!file) throw Error("Unknown module");
    if (loaded.has(file)) return loaded.get(file);
    const exports = {};
    loaded.set(file, exports);
    const require = (id) => {
      if (id === "react") return react;
      if (id === name) return ui;
      if (!id.startsWith("./") && !id.startsWith("../")) throw Error("Unknown module");
      return load(file.slice(0, file.lastIndexOf("/") + 1) + id);
    };
    let code;
    try {
      code = transform(files[file], {
        transforms: ["typescript", "jsx", "imports"],
        production: true,
        jsxRuntime: "classic",
      }).code;
    } catch {
      throw Error("Invalid TSX");
    }
    new Function("exports", "require", "React", "'use strict';\n" + code)(exports, require, React);
    return exports;
  }
  return (path) => {
    const entry = load(path).default;
    if (typeof entry !== "function") throw Error("Missing default export");
    return entry;
  };
}

const builtin = "local.chat";
const qualify = (owner, id) => (id.includes("#") ? id : owner + "#" + id);
const kebab = (value) => value.replace(/([a-z])([A-Z])/g, "$1-$2").toLowerCase();

// Topological ordering with deterministic resolution for absent anchors and
// cycles. Explicit profile order takes precedence over package hints.
function order(items) {
  function compare(a, b) {
    return (a.order ?? 0) - (b.order ?? 0) || (a.id < b.id ? -1 : a.id > b.id ? 1 : 0);
  }
  const rest = items.sort(compare);
  const sorted = [];
  while (rest.length) {
    const index = rest.findIndex(
      (row) =>
        !rest.some(
          (other) => (row.after === other.id || other.before === row.id) && !(row.placed && other.placed),
        ),
    );
    sorted.push(rest.splice(Math.max(0, index), 1)[0]);
  }
  return sorted;
}

export function registry(bundle) {
  const { plugins = [], profile = {} } = bundle;
  const hidden = new Set([...(profile.hide ?? []), ...(profile.disabled ?? [])]);
  const places = new Map(
    (profile.place ?? []).map((p, i) => [p.id, { ...p, order: p.order ?? i, placed: true }]),
  );
  const Owner = React.createContext(builtin);
  const commands = new Map();
  const entries = [];
  const parts = new Map();
  const prefs = new Map();
  const subscribers = new Map();
  let pending = null,
    dispatching = false;
  function action(invoke) {
    pending = Object.create(null);
    dispatching = true;
    try {
      return invoke();
    } finally {
      dispatching = false;
    }
  }
  function finish(batch) {
    if (pending && Object.keys(pending).length) batch.push({ op: "store", changes: pending });
    pending = null;
    return batch;
  }
  function useStore(key, fallback) {
    const id = React.useContext(Owner) + "#" + key;
    const subscribe = React.useCallback(
      (fn) => {
        if (!subscribers.has(id)) subscribers.set(id, new Set());
        const group = subscribers.get(id);
        group.add(fn);
        return () => {
          if (group.delete(fn) && !group.size) subscribers.delete(id);
        };
      },
      [id],
    );
    const read = () => prefs.get(id);
    const value = React.useSyncExternalStore(subscribe, read);
    return [
      value ?? fallback,
      (next) => {
        if (!dispatching || !key || id.length > 512) throw Error("Invalid preference action");
        const update = typeof next === "function" ? next(read() ?? fallback) : next;
        if (update == null) prefs.delete(id);
        else prefs.set(id, JSON.parse(JSON.stringify(update)));
        pending[id] = read() ?? null;
        subscribers.get(id)?.forEach((fn) => fn());
      },
    ];
  }

  function resolveCommand(id, props = {}) {
    const qualified = qualify(builtin, id);
    if (profile.disabled?.includes(qualified)) return null;
    const entry = commands.get(qualified);
    const command = entry?.command ?? qualified;
    if (!command.startsWith("local.chat#") || profile.disabled?.includes(command)) return null;
    return {
      command: command.slice(builtin.length + 1),
      target: entry?.target ?? props.target,
      label: props.label ?? entry?.title,
      disabled: !!props.disabled,
    };
  }
  const Pressable = React.forwardRef(function Pressable(props, ref) {
    if (!props.command) return <NativePressable {...props} ref={ref} />;
    const command = resolveCommand(props.command, props);
    return command && <NativePressable {...props} {...command} ref={ref} />;
  });
  const NativePressable = "Pressable";

  const placed = (item) => {
    const id = qualify(item.owner ?? builtin, item.id);
    return { ...item, ...places.get(id), id };
  };
  function contributions(name, defaults = []) {
    const records = Array.isArray(defaults) ? { [name]: defaults } : defaults;
    const builtins = Object.entries(records).flatMap(([slot, group]) =>
      group.map((item, order) => placed({ slot, order, ...item })),
    );
    return order([...builtins, ...entries].filter((item) => item.slot === name && !hidden.has(item.id)));
  }
  function Slot({ name, defaults, ...props }) {
    return contributions(name, defaults).map(({ id, owner, component: Component }) => (
      <Owner.Provider key={id} value={owner ?? builtin}>
        <Component {...props} />
      </Owner.Provider>
    ));
  }
  function resolvePart(name, fallback) {
    if (!parts.has(name)) parts.set(name, new Map());
    const resolved = parts.get(name);
    if (resolved.has(fallback)) return resolved.get(fallback);
    const matches = order(entries.filter((entry) => entry.part === name && !hidden.has(entry.id)));
    const chosen = matches.find((e) => e.mode !== "wrap" && e.id === profile.replace?.[name]);
    let Current = hidden.has(qualify(builtin, kebab(name))) ? () => null : fallback;
    if (chosen) {
      const Replacement = chosen.component;
      Current = (props) => (
        <Owner.Provider value={chosen.owner}>
          <Replacement {...props} />
        </Owner.Provider>
      );
    }
    for (const item of matches.filter((e) => e.mode === "wrap").reverse()) {
      const Next = Current,
        Wrapper = item.component;
      const Inherited = (props) => (
        <Owner.Provider value={builtin}>
          <Next {...props} />
        </Owner.Provider>
      );
      Current = (props) => (
        <Owner.Provider value={item.owner}>
          <Wrapper {...props} Inherited={Inherited} />
        </Owner.Provider>
      );
    }
    resolved.set(fallback, Current);
    return Current;
  }
  function resolveTemplate(name, fallback) {
    const matches = order(entries.filter((item) => item.part === name && !hidden.has(item.id)));
    const chosen = matches.find((e) => e.mode !== "wrap" && e.id === profile.replace?.[name]);
    let result = chosen?.component ?? fallback;
    for (const { component: Wrapper } of matches.filter((e) => e.mode === "wrap").reverse()) {
      const Inherited = result;
      result = (props) => Wrapper({ ...props, Inherited });
    }
    return result;
  }
  function Part({ name, fallback, ...props }) {
    const Component = resolvePart(name, fallback);
    return <Component {...props} />;
  }

  function install(ui) {
    for (const plugin of plugins) {
      for (const entry of plugin.commands ?? []) {
        const id = qualify(plugin.id, entry.id);
        if (commands.has(id) || !entry.command) throw Error("Invalid command registration");
        commands.set(id, { ...entry, command: qualify(builtin, entry.command) });
      }
    }
    for (const plugin of plugins) {
      const load = modules(plugin.modules, "@char/ui", ui);
      for (const item of plugin.contributes) {
        const owner = plugin.id;
        const entry = placed({ ...item, owner });
        if (hidden.has(entry.id)) continue;
        if (entry.entry) entry.component = load(entry.entry);
        else if (entry.command) {
          const id = qualify(owner, entry.command);
          entry.component = () => {
            const command = resolveCommand(id, entry);
            return command && <ui.Button {...command}>{command.label}</ui.Button>;
          };
        } else throw Error("Invalid contribution");
        if (entry.before) entry.before = qualify(owner, entry.before);
        if (entry.after) entry.after = qualify(owner, entry.after);
        entries.push(entry);
      }
    }
  }
  function restore(data) {
    const changed = [];
    for (const key of new Set([...prefs.keys(), ...Object.keys(data)])) {
      const value = data[key];
      if (JSON.stringify(prefs.get(key)) === JSON.stringify(value)) continue;
      if (value == null) prefs.delete(key);
      else prefs.set(key, value);
      changed.push(key);
    }
    return () => changed.forEach((id) => subscribers.get(id)?.forEach((fn) => fn()));
  }
  function inspect() {
    return {
      region: bundle.region,
      sdk: 1,
      contributions: entries.map(({ id, part, slot, owner }) => ({ id, part, slot, owner })),
      commands: [...commands.keys()],
      shortcuts: bundle.shortcuts ?? [],
    };
  }
  return {
    install,
    restore,
    action,
    finish,
    ui: {
      Pressable,
      Slot,
      Part,
      useStore,
      resolvePart,
      resolveTemplate,
      contributions,
      resolveCommand,
      inspect,
    },
  };
}
