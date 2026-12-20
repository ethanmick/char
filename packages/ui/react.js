import { drain } from "./queue.js";
// Synchronous custom renderer. Each host instance is a retained native description.
// Event handlers stay inside this process. Rune only sees IDs and serializable props.
import React from "react";
import reconciler from "react-reconciler";
import { ConcurrentRoot, DefaultEventPriority } from "react-reconciler/constants";
export { React };
// Describe only public data. Never serialize closures, children or React internals.
const kinds = new Set([
  "TextInput",
  "Region",
  "Mount",
  "Editor",
  "Spinner",
  "Protection",
  "Conversation",
  "Markdown",
  "Menu",
  "Sidebar",
  "Box",
  "ScrollView",
  "Pressable",
  "Text",
  "Icon",
  "SearchInput",
  "Browser",
]);
const layout = [
  "height",
  "width",
  "grow",
  "gap",
  "px",
  "pt",
  "radius",
  "fill",
  "border",
  "center",
  "pb",
  "py",
  "full",
  "fillHeight",
  "maxWidth",
  "wrap",
  "drag",
  "align",
  "justify",
  "shadow",
  "help",
  "control",
  "multiline",
  "selectable",
];
function propsOf(type, p) {
  if (!kinds.has(type)) throw Error("Unknown native component");
  const props = {};
  for (const key of layout) if (p[key] !== undefined) props[key] = p[key];
  switch (type) {
    case "Box":
      return { ...props, direction: p.direction };
    case "TextInput":
      return { ...props, label: p.label, placeholder: p.placeholder, initial: p.defaultValue };
    case "Mount":
      return { ...props, name: p.name, session: p.session?.id ?? p.session };
    case "Conversation":
      return { ...props, placement: p.placement, presentation: p.presentation ?? {}, session: p.session?.id ?? p.session };
    case "Editor":
      return { ...props, placeholder: p.placeholder, session: p.session, label: p.label };
    case "Markdown":
      return { ...props, source: p.source };
    case "Menu":
      return { ...props, label: p.label, value: p.value, options: p.options, command: p.command, editor: p.editor };

    case "ScrollView":
      return { ...props, rowHeight: p.rowHeight };
    case "Pressable":
      if (p.command ? p.onClick != null : typeof p.onClick !== "function") throw Error("Missing click handler");
      return {
        ...props,
        command: p.command,
        target: p.target,
        label: p.label,
        disabled: !!p.disabled,
        active: !!p.active,
      };
    case "Text":
      return { ...props, text: p.children, target: p.target, size: p.size, weight: p.weight, color: p.color };
    case "Icon":
      return { ...props, icon: p.name, size: p.size, color: p.color };
    default:
      return props;
  }
}
const no = () => false,
  noop = () => {},
  identity = (x) => x;
export function create(rootType = "Sidebar") {
  const mobile = rootType === "View";
  function describe(type, props) {
    if (!mobile) return propsOf(type, props);
    switch (type) {
      case "View":
        return {};
      case "Box":
        return { direction: props.direction, gap: props.gap };
      case "Text":
        return { text: props.children };
      case "Pressable":
        if (typeof props.onClick !== "function") throw Error("Missing click handler");
        return { label: props.label };
      case "Picker":
      case "Toggle":
        if (typeof props.onChange !== "function") throw Error("Missing change handler");
        return { label: props.label, value: props.value };
      default:
        throw Error("Unknown native component");
    }
  }
  let priority = 0,
    error;
  let nextId = 0,
    ops = [];
  const container = { id: 0, children: [] };
  const handlers = new Map();
  const ranges = new Map();
  const editors = new Set();
  function bind({ id, type, props }) {
    if (mobile && (type === "Picker" || type === "Toggle")) handlers.set(id, props.onChange);
    if (type === "Menu" || type === "TextInput") handlers.set(id, props.onChange);
    if (type === "Pressable") handlers.set(id, props.onClick);
    if (type === "ScrollView") ranges.set(id, props.onRange);
    if (type === "SearchInput") editors.add(id);
  }
  function checkChild(parent, child) {
    if (parent.id === 0 ? child.type !== rootType : child.type === rootType) {
      throw Error("Expected one Sidebar root");
    }
    if (parent.id && ![rootType, "Box", "Pressable", "ScrollView", "Menu"].includes(parent.type)) {
      throw Error("Unexpected child");
    }
  }
  function mount(node) {
    const { id, type, props, children } = node;
    ops.push({ op: "create", id, type, ...describe(type, props) });
    bind(node);
    for (const child of children) {
      checkChild(node, child);
      mount(child);
      ops.push({ op: "insert", parent: id, id: child.id });
    }
  }
  function detach(node) {
    handlers.delete(node.id);
    ranges.delete(node.id);
    editors.delete(node.id);
    node.children.forEach(detach);
  }
  function remove(parent, child) {
    parent.children.splice(parent.children.indexOf(child), 1);
    detach(child);
    ops.push({ op: "remove", id: child.id });
  }
  function insert(parent, child, before) {
    checkChild(parent, child);
    const children = parent.children;
    const old = children.indexOf(child);
    if (old < 0) mount(child);
    else children.splice(old, 1);
    const index = before ? children.indexOf(before) : children.length;
    children.splice(index, 0, child);
    if (old !== index) ops.push({ op: old < 0 ? "insert" : "move", parent: parent.id, id: child.id, index });
  }
  const tasks = [];
  const renderer = reconciler({
    rendererPackageName: "char",
    rendererVersion: "1",
    isPrimaryRenderer: true,
    supportsMutation: true,
    supportsPersistence: false,
    supportsHydration: false,
    getRootHostContext: () => true,
    getChildHostContext: identity,
    getPublicInstance: identity,
    prepareForCommit: () => null,
    resetAfterCommit: noop,
    detachDeletedInstance: noop,
    createInstance: (type, props) => ({ id: ++nextId, type, props, children: [] }),
    createTextInstance: () => {
      throw Error("Use Text for strings");
    },
    shouldSetTextContent: (type) => type === "Text",
    finalizeInitialChildren: no,
    commitUpdate: (node, type, prev, next) => {
      node.props = next;
      bind(node);
      const a = describe(type, prev),
        b = describe(type, next);
      const changed = [...new Set([...Object.keys(a), ...Object.keys(b)])].filter((k) => a[k] !== b[k]);
      if (changed.length === 1 && changed[0] === "text") {
        ops.push({ op: "text", id: node.id, text: b.text });
      } else if (changed.length) {
        ops.push({ op: "props", id: node.id, type, ...b });
      }
    },
    appendInitialChild: (parent, child) => parent.children.push(child),
    appendChild: (p, c) => insert(p, c),
    appendChildToContainer: (p, c) => insert(p, c),
    removeChild: remove,
    removeChildFromContainer: remove,
    insertBefore: insert,
    insertInContainerBefore: insert,
    clearContainer: (c) => {
      while (c.children.length) remove(c, c.children.at(-1));
    },
    getCurrentUpdatePriority: () => priority,
    setCurrentUpdatePriority: (v) => {
      priority = v;
    },
    resolveUpdatePriority: () => priority || DefaultEventPriority,
    maySuspendCommit: no,
    maySuspendCommitOnUpdate: no,
    maySuspendCommitInSyncRender: no,
    shouldAttemptEagerTransition: no,
    NotPendingTransition: null,
    HostTransitionContext: React.createContext(null),
    supportsMicrotasks: true,
    scheduleMicrotask: (fn) => tasks.push(fn),
    scheduleTimeout: () => {
      throw Error("Timed work is unsupported");
    },
    cancelTimeout: noop,
    noTimeout: -1,
  });
  const fail = (e) => {
    error = e;
  };
  const root = renderer.createContainer(
    container,
    ConcurrentRoot,
    null,
    false,
    null,
    "char-",
    fail,
    noop,
    fail,
    noop,
  );
  return function update(element, click, range, notify, action = (fn) => fn()) {
    error = null;
    renderer.flushSyncFromReconciler(() => {
      if (click) {
        try {
          const result = action(() =>
            mobile || typeof click === "object"
              ? handlers.get(click.id)?.(click.value)
              : handlers.get(click)?.(),
          );
          if (result?.then) throw Error();
        } catch {
          throw Error("Button callback failed");
        }
      }
      if (range) ranges.get(range.id)?.({ start: range.start, count: range.count });
      notify();
      if (element) renderer.updateContainerSync(element, root, null, null);
    });
    renderer.flushSyncWork();
    drain(tasks);
    renderer.flushPassiveEffects();
    drain(tasks);
    if (error) throw error;
    if (editors.size > 1) throw Error("Duplicate SearchInput");
    if (container.children.length !== 1 || container.children[0].type !== rootType) {
      throw Error("Expected a Sidebar");
    }
    const batch = ops;
    ops = [];
    if (mobile) {
      // The bounded composer tree crosses a thread boundary as one atomic frame.
      let remaining = 48;
      function snapshot({ id, type, children, props }, depth) {
        if (--remaining < 0 || depth > 8) throw Error("View size");
        return { id, type, ...describe(type, props), children: children.map((c) => snapshot(c, depth + 1)) };
      }
      return snapshot(container.children[0], 0);
    }
    return batch;
  };
}
