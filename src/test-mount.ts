// Tests only: mounts a Vue component without a browser (no jsdom), on a tree of plain objects, so its
// real setup, event handlers and async flows run. An element's props hold its attributes and handlers.
// Vitest compiles .vue files for server rendering here: the setup is kept, and the template (when
// given, plain JavaScript only) compiled again for this renderer. Child components: mock their imports.
import { compile, createRenderer, ssrContextKey, type Component } from "vue";
import { compileScript, parse } from "vue/compiler-sfc";

export interface FakeNode {
  tag: string;
  props: Record<string, any>;
  children: FakeNode[];
  parent: FakeNode | null;
  text: string;
}

const node = (tag: string, text = ""): FakeNode => ({ tag, props: {}, children: [], parent: null, text });

function detach(child: FakeNode) {
  const parent = child.parent;
  if (!parent) return;
  parent.children.splice(parent.children.indexOf(child), 1);
  child.parent = null;
}

function insert(child: FakeNode, parent: FakeNode, anchor?: FakeNode | null) {
  detach(child);
  const at = anchor ? parent.children.indexOf(anchor) : -1;
  parent.children.splice(at < 0 ? parent.children.length : at, 0, child);
  child.parent = parent;
}

const { createApp } = createRenderer<FakeNode, FakeNode>({
  createElement: (tag) => node(tag),
  createText: (text) => node("#text", text),
  createComment: (text) => node("#comment", text),
  setText: (n, text) => {
    n.text = text;
  },
  setElementText: (el, text) => {
    for (const c of [...el.children]) detach(c);
    if (text) insert(node("#text", text), el);
  },
  insert,
  remove: detach,
  parentNode: (n) => n.parent,
  nextSibling: (n) => n.parent?.children[n.parent.children.indexOf(n) + 1] ?? null,
  patchProp: (el, key, _prev, next) => {
    el.props[key] = next;
  },
});

/**
 * source: the .vue file's text, to render its template. Without it, nothing is rendered: the
 * component's state and functions are used directly.
 */
export function mount(component: Component, source?: string) {
  const descriptor = source ? parse(source).descriptor : undefined;
  const render =
    descriptor?.template &&
    compile(descriptor.template.content, { prefixIdentifiers: true, bindingMetadata: compileScript(descriptor, { id: "test" }).bindings });
  const root = node("root");
  const app = createApp(render ? { ...(component as object), render } : component);
  app.provide(ssrContextKey, {});
  app.config.warnHandler = (msg) => {
    if (!msg.includes("missing template or render function")) console.warn(msg);
  };
  app.mount(root);
  // The setup's bindings (internal to Vue: a <script setup> component exposes none).
  const instance = (app as unknown as { _instance: { setupState: Record<string, any> } })._instance;
  return { root, state: instance.setupState, unmount: () => app.unmount() };
}

export function textOf(n: FakeNode): string {
  if (n.tag === "#text") return n.text;
  return n.tag === "#comment" ? "" : n.children.map(textOf).join("");
}

export function findAll(n: FakeNode, match: (n: FakeNode) => boolean): FakeNode[] {
  return [...(match(n) ? [n] : []), ...n.children.flatMap((c) => findAll(c, match))];
}

/** Lets pending promises and Vue's updates run (real timers). */
export const settle = async (rounds = 5) => {
  for (let i = 0; i < rounds; i++) await new Promise((r) => setTimeout(r, 0));
};
