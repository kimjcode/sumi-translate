import { describe, expect, it } from "vitest";
import { shouldKeepPolling, showRestartButton } from "./permission";

describe("showRestartButton", () => {
  it("pending 時一律顯示", () => {
    expect(showRestartButton("pending")).toBe(true);
    expect(showRestartButton("pending", { requested: false, troubleOpen: false })).toBe(true);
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
    expect(shouldKeepPolling("pending")).toBe(true);
    expect(shouldKeepPolling("denied")).toBe(true);
    expect(shouldKeepPolling(null)).toBe(true);
  });
});
