import { describe, expect, it } from "vitest";
import { AI_IDLE_MS, PREVIEW_DEBOUNCE_MS, shouldApply } from "./retranslate";

describe("shouldApply", () => {
  it("最新版本的預覽與完整譯文都顯示", () => {
    expect(shouldApply("preview", 3, 3, null)).toBe(true);
    expect(shouldApply("full", 3, 3, null)).toBe(true);
  });

  it("使用者重新打字後，進行中的 AI 結果丟掉，不蓋掉新預覽", () => {
    expect(shouldApply("full", 3, 4, null)).toBe(false);
    expect(shouldApply("full", 3, 4, 3)).toBe(false);
  });

  it("過時的預覽也丟掉", () => {
    expect(shouldApply("preview", 2, 3, null)).toBe(false);
  });

  it("同一版本已有完整譯文時，晚到的預覽不蓋掉它", () => {
    expect(shouldApply("preview", 3, 3, 3)).toBe(false);
    // 完整譯文是舊版本的就不影響新預覽
    expect(shouldApply("preview", 4, 4, 3)).toBe(true);
  });

  it("AI 要等比預覽更久的停頓", () => {
    expect(AI_IDLE_MS).toBeGreaterThan(PREVIEW_DEBOUNCE_MS);
  });
});
