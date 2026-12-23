// @vitest-environment view
import { afterAll, beforeAll, beforeEach, describe, expect, it, vi } from "vitest";
import type { Component } from "vue";
import type { Settings } from "../settings";
import { createViewApp, enter, ViewNode } from "./view-nodes";
import ItemCheckSettings from "./ItemCheckSettings.vue";

const { invoke } = vi.hoisted(() => {
  vi.stubGlobal("window", { setTimeout, clearTimeout });
  vi.stubGlobal("localStorage", { getItem: () => null, setItem() {} });
  return { invoke: vi.fn() };
});
vi.mock("@tauri-apps/api/core", () => ({ invoke }));
vi.mock("@tauri-apps/api/event", () => ({ listen: async () => () => {} }));
beforeAll(() => { vi.stubGlobal("document", { activeElement: null }); });
afterAll(() => { vi.unstubAllGlobals(); });

const flush = async () => { for (let i = 0; i < 6; i++) await new Promise((resolve) => setTimeout(resolve, 0)); };

beforeEach(() => {
  invoke.mockReset();
});

async function mountItemCheck() {
  const root = new ViewNode("root");
  const app = createViewApp(ItemCheckSettings as Component);
  const problems: string[] = [];
  app.config.warnHandler = (message) => problems.push(message);
  app.config.errorHandler = (error) => problems.push(String(error));
  app.mount(root);
  await flush();
  const enabledBox = () => root.all("input").find((i) => i.props.type === "checkbox")!;
  const alert = () => root.all("p").find((p) => p.props.role === "alert");
  return {
    enabledBox,
    alert,
    close: () => { expect(problems).toEqual([]); app.unmount(); },
  };
}

describe("item check options", () => {
  it("shows the saved value and the error when a change can't be saved, then clears the error", async () => {
    const saved = { mapCheck: { enabled: true, active: 0, profiles: [{ name: "A", brick: [], danger: [], wanted: [] }] }, itemCheck: { enabled: true }, myGear: {} } as unknown as Settings;
    let refuse = true;
    invoke.mockImplementation(async (command, args) => {
      if (command === "get_settings") return saved;
      if (command !== "save_settings") return undefined;
      if (refuse) throw new Error("disk full");
      return { ...saved, itemCheck: { ...saved.itemCheck, ...args.changes.itemCheck } };
    });
    const { enabledBox, alert, close } = await mountItemCheck();
    expect(enabledBox().props.checked).toBe(true);
    expect(alert()).toBeUndefined();

    await enter(enabledBox(), "");
    await flush();
    expect(enabledBox().props.checked).toBe(true);
    expect(alert()?.text).toBe("Settings could not be saved. Please try again.");

    refuse = false;
    await enter(enabledBox(), "");
    await flush();
    expect(enabledBox().props.checked).toBe(false);
    expect(alert()).toBeUndefined();
    close();
  });

  it("shows a reload error when both saving and reloading fail", async () => {
    const saved = { mapCheck: { enabled: true, active: 0, profiles: [{ name: "A", brick: [], danger: [], wanted: [] }] }, itemCheck: { enabled: true }, myGear: {} } as unknown as Settings;
    let loaded = false;
    invoke.mockImplementation(async (command) => {
      if (command === "get_settings") {
        if (!loaded) { loaded = true; return saved; }
        throw new Error("disk unreadable");
      }
      if (command === "save_settings") throw new Error("disk full");
      return undefined;
    });
    const { enabledBox, alert, close } = await mountItemCheck();
    await enter(enabledBox(), "");
    await flush();
    expect(alert()?.text).toBe("Settings could not be saved or reloaded. Reopen Options to check the saved values.");
    close();
  });
});
