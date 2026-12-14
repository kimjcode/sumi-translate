import { describe, expect, it } from "vitest";
import type { WbTranslation } from "../services/api";
import { AI_IDLE_MS, PREVIEW_DEBOUNCE_MS, previewIsFinal, shouldApply, shouldAutoTranslate } from "./retranslate";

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

const ok = (origin: "ai" | "ai_unverified" | "apple" | "mt"): WbTranslation => ({
  kind: "ok",
  translated: "x",
  detected_source: "en",
  truncated: false,
  target_lang: "zh-TW",
  origin,
  engine: origin === "mt" ? "Google" : "Apple 翻譯",
});

describe("previewIsFinal", () => {
  it("預覽已由 MT 回傳：取消完整翻譯（不會再打一次同一個 MT）", () => {
    expect(previewIsFinal(ok("mt"))).toBe(true);
  });

  it("Apple 快速模式預覽：完整翻譯照跑（還要跑 AI＋比對）", () => {
    expect(previewIsFinal(ok("apple"))).toBe(false);
  });

  it("超過本機長文上限、機密、空白：完整翻譯也是同樣結果，取消", () => {
    expect(previewIsFinal({ kind: "too_long", message: "超過本機長文上限", target_lang: "en" })).toBe(true);
    expect(previewIsFinal({ kind: "secret" })).toBe(true);
    expect(previewIsFinal({ kind: "empty" })).toBe(true);
  });

  it("預覽失敗或過時：不影響完整翻譯", () => {
    expect(previewIsFinal({ kind: "error", message: "x", target_lang: "en" })).toBe(false);
    expect(previewIsFinal({ kind: "stale" })).toBe(false);
  });

  it("MT 預覽取消完整翻譯後，手動「AI 翻譯」（新版本號）與下一次預覽照常顯示", () => {
    // 預覽不設 fullShownRev；手動 AI 翻譯會先把版本號 +1
    expect(shouldApply("full", 4, 4, null)).toBe(true);
    expect(shouldApply("preview", 5, 5, null)).toBe(true);
  });
});

describe("shouldAutoTranslate", () => {
  it("Glance 翻譯中／失敗時展開（有原文、沒譯文）：自動跑完整翻譯", () => {
    expect(shouldAutoTranslate({ original: "Hello", translated: "" })).toBe(true);
  });
  it("已有譯文、空白 Workbench、只有空白字元：不自動翻", () => {
    expect(shouldAutoTranslate({ original: "Hello", translated: "你好" })).toBe(false);
    expect(shouldAutoTranslate({ original: "", translated: "" })).toBe(false);
    expect(shouldAutoTranslate({ original: "  \n", translated: "" })).toBe(false);
  });
});
