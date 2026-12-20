import { vi } from "vitest";
import { createRenderer, ssrContextKey, type Component } from "vue";

/** Lets pending promises and Vue's updates run. */
export async function settle() {
  for (let i = 0; i < 5; i++) await new Promise((r) => setTimeout(r, 0));
}

/**
 * Mounts a component with a renderer that draws nothing: returns its state and functions.
 * Vitest compiles .vue files for the server (no render function, an SSR context wanted).
 */
export async function mountState(component: Component, props?: Record<string, unknown>): Promise<Record<string, any>> {
  vi.stubGlobal("window", { setTimeout, clearTimeout });
  const node = () => ({});
  const { createApp } = createRenderer<object, object>({
    createElement: node, createText: node, createComment: node, insert() {}, remove() {}, patchProp() {},
    setText() {}, setElementText() {}, parentNode: () => null, nextSibling: () => null,
  });
  const app = createApp(component, props);
  app.provide(ssrContextKey, {});
  app.config.warnHandler = (msg) => {
    if (!msg.includes("missing template or render function")) console.warn(msg);
  };
  app.mount({});
  await settle();
  return (app as unknown as { _instance: { setupState: Record<string, any> } })._instance.setupState;
}
