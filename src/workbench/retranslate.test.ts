import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { WbTranslation } from "../services/api";
import {
  AI_IDLE_MS,
  createRetranslateScheduler,
  PREVIEW_DEBOUNCE_MS,
  previewIsFinal,
  shouldApply,
  shouldAutoTranslate,
  sourceFromInput,
} from "./retranslate";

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

const ok = (origin: "ai" | "ai_unverified" | "apple" | "mt", final: boolean): WbTranslation => ({
  kind: "ok",
  translated: "x",
  detected_source: "en",
  truncated: false,
  target_lang: "zh-TW",
  origin,
  engine: origin === "mt" ? "Google" : "Apple 翻譯",
  final,
  notice: null,
});

describe("previewIsFinal", () => {
  it("譯文看後端的 final：MT 預覽、長文翻繁中的快速模式 → 取消完整翻譯", () => {
    expect(previewIsFinal(ok("mt", true))).toBe(true);
    expect(previewIsFinal(ok("apple", true))).toBe(true);
  });

  it("一般長度的 Apple 快速模式預覽：完整翻譯照跑（還要跑 AI＋比對）", () => {
    expect(previewIsFinal(ok("apple", false))).toBe(false);
  });

  it("超過本機長文上限、機密、空白：完整翻譯也是同樣結果，取消", () => {
    expect(previewIsFinal({ kind: "too_long", message: "超過本機長文上限", target_lang: "en" })).toBe(true);
    expect(previewIsFinal({ kind: "secret" })).toBe(true);
    expect(previewIsFinal({ kind: "empty" })).toBe(true);
  });

  it("預覽失敗或過時：不影響完整翻譯", () => {
    expect(previewIsFinal({ kind: "error", message: "x", target_lang: "en", final: false })).toBe(false);
    expect(previewIsFinal({ kind: "stale" })).toBe(false);
  });

  it("MT 預覽取消完整翻譯後，手動「重新翻譯」（新版本號）與下一次預覽照常顯示", () => {
    // 預覽不設 fullShownRev；手動重新翻譯會先把版本號 +1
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

describe("createRetranslateScheduler（issues #29）", () => {
  beforeEach(() => {
    vi.useFakeTimers();
  });
  afterEach(() => {
    vi.useRealTimers();
  });

  // 預覽在 delayMs 後回來，回傳 isFinal（或 "reject" 表示呼叫失敗）。
  function setup(replies: { delayMs: number; result: boolean | "reject" }[]) {
    const previews: string[] = [];
    const fulls: string[] = [];
    let i = 0;
    const s = createRetranslateScheduler({
      sendPreview: (text) => {
        previews.push(text);
        const r = replies[i++] ?? { delayMs: 0, result: false };
        return new Promise<boolean>((resolve, reject) =>
          setTimeout(() => (r.result === "reject" ? reject(new Error("x")) : resolve(r.result)), r.delayMs),
        );
      },
      sendFull: (text) => {
        fulls.push(text);
      },
    });
    return { s, previews, fulls };
  }

  it("① 預覽 0.4 秒就回來、是最終結果 → 1.5 秒時不送完整翻譯", async () => {
    const { s, previews, fulls } = setup([{ delayMs: 50, result: true }]);
    s.schedule("A", PREVIEW_DEBOUNCE_MS);
    await vi.advanceTimersByTimeAsync(5_000);
    expect(previews).toEqual(["A"]);
    expect(fulls).toEqual([]);
  });

  it("② 預覽 2 秒才回來（超過 1.5 秒）、是最終結果 → 完整翻譯一次都沒送", async () => {
    const { s, fulls } = setup([{ delayMs: 1_600, result: true }]);
    s.schedule("A", PREVIEW_DEBOUNCE_MS);
    await vi.advanceTimersByTimeAsync(AI_IDLE_MS);
    expect(fulls).toEqual([]); // 到期時預覽還在飛：等
    await vi.advanceTimersByTimeAsync(5_000);
    expect(fulls).toEqual([]);
  });

  it("雲端優先（Q2）：0.4 秒送出單段，成功或失敗（含退回本機後才回來）都是最終結果 → 不送第二段", async () => {
    const cloudOk = previewIsFinal(ok("mt", true));
    const fallbackOk = previewIsFinal({ ...ok("ai", true), notice: "連不上 Google，已改用本機翻譯" } as WbTranslation);
    const cloudErr = previewIsFinal({ kind: "error", message: "連不上 Google — 請檢查網路", target_lang: "en", final: true });
    const { s, previews, fulls } = setup([
      { delayMs: 300, result: cloudOk },
      { delayMs: 4_000, result: fallbackOk },
      { delayMs: 2_000, result: cloudErr },
    ]);
    for (const text of ["A", "B", "C"]) {
      s.schedule(text, PREVIEW_DEBOUNCE_MS);
      await vi.advanceTimersByTimeAsync(PREVIEW_DEBOUNCE_MS);
      expect(previews[previews.length - 1]).toBe(text); // 停頓 0.4 秒就送
      await vi.advanceTimersByTimeAsync(10_000);
    }
    expect(fulls).toEqual([]);
  });

  it("③ 預覽很慢、不是最終結果 → 預覽回來後立刻送完整翻譯，只送一次", async () => {
    const { s, fulls } = setup([{ delayMs: 1_600, result: false }]);
    s.schedule("A", PREVIEW_DEBOUNCE_MS);
    await vi.advanceTimersByTimeAsync(AI_IDLE_MS);
    expect(fulls).toEqual([]);
    await vi.advanceTimersByTimeAsync(PREVIEW_DEBOUNCE_MS + 1_600 - AI_IDLE_MS); // 預覽剛回來
    expect(fulls).toEqual(["A"]);
    await vi.advanceTimersByTimeAsync(5_000);
    expect(fulls).toEqual(["A"]);
  });

  it("預覽快、不是最終結果 → 照常在 1.5 秒送完整翻譯一次", async () => {
    const { s, fulls } = setup([{ delayMs: 100, result: false }]);
    s.schedule("A", PREVIEW_DEBOUNCE_MS);
    await vi.advanceTimersByTimeAsync(AI_IDLE_MS - 1);
    expect(fulls).toEqual([]);
    await vi.advanceTimersByTimeAsync(1);
    expect(fulls).toEqual(["A"]);
    await vi.advanceTimersByTimeAsync(5_000);
    expect(fulls).toEqual(["A"]);
  });

  it("等待中預覽失敗（呼叫被拒）→ 立刻送完整翻譯，不再等 1.5 秒", async () => {
    const { s, fulls } = setup([{ delayMs: 2_000, result: "reject" }]);
    s.schedule("A", PREVIEW_DEBOUNCE_MS);
    await vi.advanceTimersByTimeAsync(PREVIEW_DEBOUNCE_MS + 2_000);
    expect(fulls).toEqual(["A"]);
  });

  it("④ 等待期間使用者又打字 → 舊的等待作廢，只照新版本走", async () => {
    const { s, previews, fulls } = setup([
      { delayMs: 2_000, result: false },
      { delayMs: 100, result: false },
    ]);
    s.schedule("A", PREVIEW_DEBOUNCE_MS);
    await vi.advanceTimersByTimeAsync(1_700); // A 的 1.5 秒已到、正在等預覽
    s.schedule("AB", PREVIEW_DEBOUNCE_MS);
    await vi.advanceTimersByTimeAsync(5_000);
    expect(previews).toEqual(["A", "AB"]);
    expect(fulls).toEqual(["AB"]); // A 的預覽晚回來也不觸發完整翻譯
  });

  it("等待中手動按「重新翻譯」→ 中斷等待直接送；預覽晚回來也不再送第二次", async () => {
    const { s, fulls } = setup([{ delayMs: 2_000, result: false }]);
    s.schedule("A", PREVIEW_DEBOUNCE_MS);
    await vi.advanceTimersByTimeAsync(1_700);
    s.fullNow("A");
    expect(fulls).toEqual(["A"]);
    await vi.advanceTimersByTimeAsync(5_000);
    expect(fulls).toEqual(["A"]);
  });

  it("cancel（帶入新內容）→ 計時與等待都作廢", async () => {
    const { s, previews, fulls } = setup([]);
    s.schedule("A", PREVIEW_DEBOUNCE_MS);
    s.cancel();
    await vi.advanceTimersByTimeAsync(5_000);
    expect(previews).toEqual([]);
    expect(fulls).toEqual([]);
  });
});

describe("sourceFromInput（10.3.2）", () => {
  const input = { original: "Hello", translated: "你好", target_lang: "zh-TW", origin: "ai" as const, engine: "Apple AI" };
  it("Glance 帶來譯文與來源：照樣標示，不加「· 預覽」", () => {
    expect(sourceFromInput(input)).toEqual({ origin: "ai", engine: "Apple AI", preview: false });
    expect(sourceFromInput({ ...input, origin: "mt", engine: "Google" })).toEqual({
      origin: "mt",
      engine: "Google",
      preview: false,
    });
  });
  it("翻譯中／失敗時展開、空白 Workbench：不標示", () => {
    expect(sourceFromInput({ ...input, translated: "", origin: null, engine: "" })).toBeNull();
    expect(sourceFromInput({ original: "", translated: "", target_lang: "zh-TW", origin: null, engine: "" })).toBeNull();
  });
});
