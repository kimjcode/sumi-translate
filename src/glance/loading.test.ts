import { describe, expect, it } from "vitest";
import { loadingHint, SLOW_HINT_MS } from "./loading";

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
