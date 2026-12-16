import { describe, expect, it } from "vitest";
import { applyLoadingNote, loadingHint, SLOW_HINT_MS } from "./loading";
import type { GlanceState } from "../services/api";

describe("loadingHint（10.3.3）", () => {
  it("等不到 3 秒：不顯示（一般翻譯不閃提示）", () => {
    expect(loadingHint(0)).toBeNull();
    expect(loadingHint(SLOW_HINT_MS - 1)).toBeNull();
  });
  it("等滿 3 秒：顯示「翻譯中，較長的內容需要幾秒…」", () => {
    expect(SLOW_HINT_MS).toBe(3000);
    expect(loadingHint(SLOW_HINT_MS)).toBe("翻譯中，較長的內容需要幾秒…");
    expect(loadingHint(10_000)).toBe("翻譯中，較長的內容需要幾秒…");
  });
});

describe("applyLoadingNote（退回本機即時提示）", () => {
  const loading: GlanceState = { kind: "loading", original: "你好", truncated: false, target_lang: "en", provider: "" };
  it("翻譯中：補上狀態文字，其他欄位不變", () => {
    expect(applyLoadingNote(loading, "連不上 Google，改用本機翻譯中…")).toEqual({
      ...loading,
      note: "連不上 Google，改用本機翻譯中…",
    });
  });
  it("結果、錯誤已經出來或還沒有狀態：不動", () => {
    const error: GlanceState = { kind: "error", message: "x" };
    expect(applyLoadingNote(error, "連不上 Google，改用本機翻譯中…")).toBe(error);
    expect(applyLoadingNote(null, "連不上 Google，改用本機翻譯中…")).toBeNull();
  });
});
