import { drain } from "./queue.js";
// Synchronous custom renderer. Each host instance is a retained native description.
// Event handlers stay inside this process. Rune only sees IDs and serializable props.
import React from "react";
import reconciler from "react-reconciler";
import { ConcurrentRoot, DefaultEventPriority } from "react-reconciler/constants";
export { React };
// Describe only public data. Never serialize closures, children or React internals.
const kinds = new Set(["Sidebar", "Row", "Column", "ScrollView", "NewChat",
  "SearchField", "ArchiveFilter", "WorkspacePicker", "HostRow", "SessionRow", "Footer", "Text", "Button", "Icon"]);
function propsOf(type, p) {
  if (!kinds.has(type)) throw Error("Unknown native component");
  switch (type) {
    case "HostRow":
      return { target: p.host.id, text: p.host.name, status: p.host.state };
    case "SessionRow":
      return { target: p.session.id, text: p.session.title, active: p.active,
        disabled: !!p.disabled, status: p.session.activity === "idle" && p.session.unread
          ? "unread" : p.session.activity };
    case "Button":
      if (typeof p.onClick !== "function") throw Error("Missing click handler");
      return { text: p.children };
    case "Text": return { text: p.children, variant: p.variant };
    case "Icon": return { icon: p.name };
    default: return {};
  }
}
const no = () => false, noop = () => {}, identity = (x) => x;
export function create() {
  let priority = 0, error;
  let nextId = 0, ops = [];
  const container = { id: 0, children: [] };
  const handlers = new Map();
  function checkChild(parent, child) {
    const rootOnly = ["NewChat", "SearchField", "ArchiveFilter", "WorkspacePicker", "ScrollView", "Footer"];
    if (parent.id === 0 ? child.type !== "Sidebar" : child.type === "Sidebar") {
      throw Error("Expected one Sidebar root");
    }
    if (rootOnly.includes(child.type) &&
        (parent.type !== "Sidebar" || parent.children.some(c => c !== child && c.type === child.type))) {
      throw Error("Expected one direct Sidebar child");
    }
    if (parent.id && !["Sidebar", "Row", "Column", "ScrollView"].includes(parent.type)) {
      throw Error("Unexpected child");
    }
  }
  function mount(node) {
    const { id, type, props, children } = node;
    ops.push({ op: "create", id, type, ...propsOf(type, props) });
    if (type === "Button") handlers.set(id, props.onClick);
    for (const child of children) {
      checkChild(node, child);
      mount(child);
      ops.push({ op: "insert", parent: id, id: child.id });
    }
  }
  function detach(node) {
    handlers.delete(node.id);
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
    createTextInstance: () => { throw Error("Use Text for strings"); },
    shouldSetTextContent: type => type === "Text" || type === "Button",
    finalizeInitialChildren: no,
    commitUpdate: (node, type, prev, next) => {
      node.props = next;
      if (type === "Button") handlers.set(node.id, next.onClick);
      const a = propsOf(type, prev), b = propsOf(type, next);
      const changed = Object.keys(b).filter(k => a[k] !== b[k]);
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
    clearContainer: c => { while (c.children.length) remove(c, c.children.at(-1)); },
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
  return function update(element, click, notify) {
    error = null;
    renderer.flushSyncFromReconciler(() => {
      if (click) {
        try {
          if (handlers.get(click)?.()?.then) throw Error();
        } catch {
          throw Error("Button callback failed");
        }
      }
      notify();
      if (element) renderer.updateContainerSync(element, root, null, null);
    });
    renderer.flushSyncWork();
    drain(tasks);
    renderer.flushPassiveEffects();
    drain(tasks);
    if (error) throw error;
    if (container.children.length !== 1 || container.children[0].type !== "Sidebar") {
      throw Error("Expected a Sidebar");
    }
    const batch = ops;
    ops = [];
    return batch;
  };
}
