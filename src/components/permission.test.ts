import { describe, expect, it } from "vitest";
import { shouldKeepPolling, showRestartButton } from "./permission";

describe("showRestartButton", () => {
  it("needs_restart 時一律顯示", () => {
    expect(showRestartButton("needs_restart")).toBe(true);
    expect(showRestartButton("needs_restart", { requested: false, troubleOpen: false })).toBe(true);
  });

  it("waiting_first_key（啟動時就有權限）不顯示，重開也沒用", () => {
    expect(showRestartButton("waiting_first_key")).toBe(false);
    expect(showRestartButton("waiting_first_key", { requested: true, troubleOpen: true })).toBe(false);
  });

  it("denied：按過「啟用權限」或展開疑難排解後才顯示", () => {
    expect(showRestartButton("denied")).toBe(false);
    expect(showRestartButton("denied", { requested: false, troubleOpen: false })).toBe(false);
    expect(showRestartButton("denied", { requested: true, troubleOpen: false })).toBe(true);
    expect(showRestartButton("denied", { requested: false, troubleOpen: true })).toBe(true);
    expect(showRestartButton("denied", { requested: true, troubleOpen: true })).toBe(true);
  });

  it("ready 與尚未取得狀態時不顯示", () => {
    expect(showRestartButton("ready")).toBe(false);
    expect(showRestartButton("ready", { requested: true, troubleOpen: true })).toBe(false);
    expect(showRestartButton(null)).toBe(false);
  });
});

describe("shouldKeepPolling", () => {
  it("ready 才停止輪詢", () => {
    expect(shouldKeepPolling("ready")).toBe(false);
    expect(shouldKeepPolling("needs_restart")).toBe(true);
    expect(shouldKeepPolling("waiting_first_key")).toBe(true);
    expect(shouldKeepPolling("denied")).toBe(true);
    expect(shouldKeepPolling(null)).toBe(true);
  });
});
