import { beforeEach, describe, expect, it, vi } from "vitest";

const mocks = vi.hoisted(() => ({
  listen: vi.fn(),
  getSettings: vi.fn(),
  applyTheme: vi.fn(),
}));

vi.mock("@tauri-apps/api/event", () => ({ listen: mocks.listen }));
vi.mock("./settings", () => ({ getSettings: mocks.getSettings }));
vi.mock("./theme", () => ({
  applyTheme: mocks.applyTheme,
  normalizeTheme: (v: unknown) => v,
  setRootTheme: vi.fn(),
  THEME_CACHE_KEY: "theme",
}));

import { followSettingsTheme } from "./theme-sync";

function deferred<T>() {
  let resolve!: (value: T) => void;
  let reject!: (reason?: unknown) => void;
  const promise = new Promise<T>((res, rej) => {
    resolve = res;
    reject = rej;
  });
  return { promise, resolve, reject };
}

describe("followSettingsTheme", () => {
  beforeEach(() => {
    mocks.listen.mockReset();
    mocks.getSettings.mockReset();
    mocks.applyTheme.mockReset();
  });

  it("releases the listener when unmounted while getSettings() is pending", async () => {
    const unlisten = vi.fn();
    const pending = deferred<{ theme: string }>();
    mocks.listen.mockResolvedValue(unlisten);
    mocks.getSettings.mockReturnValue(pending.promise);

    let disposed = false;
    const task = followSettingsTheme(() => disposed);
    await Promise.resolve();
    disposed = true;
    pending.resolve({ theme: "minimal" });

    const release = await task;
    expect(unlisten).toHaveBeenCalledTimes(1);
    expect(mocks.applyTheme).not.toHaveBeenCalled();
    release();
    expect(unlisten).toHaveBeenCalledTimes(1);
  });

  it("releases the listener when unmounted while getSettings() rejects", async () => {
    const unlisten = vi.fn();
    const pending = deferred<{ theme: string }>();
    mocks.listen.mockResolvedValue(unlisten);
    mocks.getSettings.mockReturnValue(pending.promise);

    let disposed = false;
    const task = followSettingsTheme(() => disposed);
    await Promise.resolve();
    disposed = true;
    pending.reject(new Error("failed"));

    await task;
    expect(unlisten).toHaveBeenCalledTimes(1);
    expect(mocks.applyTheme).not.toHaveBeenCalled();
  });

  it("releases immediately when unmounted before listen() settles", async () => {
    const unlisten = vi.fn();
    const pending = deferred<() => void>();
    mocks.listen.mockReturnValue(pending.promise);

    let disposed = false;
    const task = followSettingsTheme(() => disposed);
    disposed = true;
    pending.resolve(unlisten);

    await task;
    expect(unlisten).toHaveBeenCalledTimes(1);
    expect(mocks.getSettings).not.toHaveBeenCalled();
  });

  it("keeps a newer settings-changed event over an older getSettings() result", async () => {
    const unlisten = vi.fn();
    let handler: ((event: { payload: { theme: string } }) => void) | undefined;
    mocks.listen.mockImplementation(async (_event, cb) => {
      handler = cb;
      return unlisten;
    });
    const pending = deferred<{ theme: string }>();
    mocks.getSettings.mockReturnValue(pending.promise);

    const task = followSettingsTheme(() => false);
    await Promise.resolve();
    handler!({ payload: { theme: "minimal" } });
    pending.resolve({ theme: "amethyst" });

    const release = await task;
    expect(mocks.applyTheme).toHaveBeenCalledTimes(1);
    expect(mocks.applyTheme).toHaveBeenCalledWith("minimal");
    expect(unlisten).not.toHaveBeenCalled();
    release();
    expect(unlisten).toHaveBeenCalledTimes(1);
  });
});
