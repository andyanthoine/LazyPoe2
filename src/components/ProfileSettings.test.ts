// @vitest-environment view
import { afterAll, beforeEach, describe, expect, it, vi } from "vitest";
import { nextTick, type Component } from "vue";
import type { MapProfile, Settings } from "../settings";
import { click, createViewApp, enter, ViewNode } from "./view-nodes";
import ProfileSettings from "./ProfileSettings.vue";

type Listener = (e: { payload: Settings }) => void;
const { invoke, listen } = vi.hoisted(() => {
  vi.stubGlobal("window", { setTimeout, clearTimeout });
  return { invoke: vi.fn(), listen: vi.fn(async (_event: string, _handler: Listener) => () => {}) };
});
vi.mock("@tauri-apps/api/core", () => ({ invoke }));
vi.mock("@tauri-apps/api/event", () => ({ listen }));
afterAll(() => { vi.unstubAllGlobals(); });

const profile = (name: string): MapProfile => ({ name, brick: [], danger: [], wanted: [] });
const flush = async () => { for (let i = 0; i < 6; i++) await new Promise((resolve) => setTimeout(resolve, 0)); };

beforeEach(() => {
  invoke.mockReset();
  listen.mockReset();
});

async function mountProfiles() {
  const settings = { mapCheck: { enabled: true, active: 0, profiles: [profile("A"), profile("B")] } } as unknown as Settings;
  invoke.mockImplementation(async (command) => (command === "get_settings" ? settings : undefined));
  let changed!: Listener;
  listen.mockImplementation(async (_event, handler) => ((changed = handler), () => {}));
  const root = new ViewNode("root");
  const app = createViewApp(ProfileSettings as Component);
  const problems: string[] = [];
  app.config.warnHandler = (message) => problems.push(message);
  app.config.errorHandler = (error) => problems.push(String(error));
  app.mount(root);
  await flush();
  const names = () => root.all("option").map((o) => o.text);
  const deleteButton = () => {
    const buttons = root.all("button");
    return buttons[buttons.length - 1]!;
  };
  return {
    root,
    settings,
    names,
    deleteButton,
    changed: async (next: Settings) => { changed({ payload: next }); await nextTick(); },
    close: () => { expect(problems).toEqual([]); app.unmount(); },
  };
}

describe("deleting a build profile", () => {
  it("asks again when another profile is picked between the two clicks", async () => {
    const { root, names, deleteButton, close } = await mountProfiles();
    await click(deleteButton());
    expect(deleteButton().hasClass("armed")).toBe(true);
    await enter(root.all("select")[0]!, "1");
    expect(deleteButton().hasClass("armed")).toBe(false);
    await click(deleteButton());
    expect(names()).toEqual(["A", "B"]);
    await click(deleteButton());
    expect(names()).toEqual(["A"]);
    close();
  });

  it("asks again when another window changes the active profile", async () => {
    const { settings, names, deleteButton, changed, close } = await mountProfiles();
    await click(deleteButton());
    expect(deleteButton().hasClass("armed")).toBe(true);
    await changed({ ...settings, mapCheck: { ...settings.mapCheck, active: 1 } });
    expect(deleteButton().hasClass("armed")).toBe(false);
    await click(deleteButton());
    expect(names()).toEqual(["A", "B"]);
    close();
  });
});
