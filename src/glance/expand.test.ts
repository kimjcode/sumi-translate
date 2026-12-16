import { describe, expect, it } from "vitest";
import { expandPayload } from "./expand";

describe("expandPayload", () => {
  it("有結果：帶原文＋譯文", () => {
    expect(
      expandPayload({
        kind: "result",
        original: "Hello",
        translated: "你好",
        detected_source: "en",
        truncated: false,
        target_lang: "zh-TW",
        provider: "Apple 翻譯",
        origin: "apple",
        source_lang: "en",
        pack_missing: false,
        fallback_notice: null,
      }),
    ).toEqual({ original: "Hello", translated: "你好", targetLang: "zh-TW", origin: "apple", engine: "Apple 翻譯" });
  });

  it("有結果：帶來源與引擎（10.3.2，例如 Google）", () => {
    const p = expandPayload({
      kind: "result",
      original: "你好",
      translated: "Hello",
      detected_source: "zh",
      truncated: false,
      target_lang: "en",
      provider: "Google",
      origin: "mt",
      source_lang: "zh",
      pack_missing: false,
      fallback_notice: null,
    });
    expect(p?.origin).toBe("mt");
    expect(p?.engine).toBe("Google");
  });

  it("翻譯中也能展開：帶原文、譯文空白（Workbench 自己翻）", () => {
    expect(
      expandPayload({ kind: "loading", original: "Hello", truncated: false, target_lang: "zh-TW", provider: "" }),
    ).toEqual({ original: "Hello", translated: "", targetLang: "zh-TW", origin: null, engine: "" });
  });

  it("翻譯失敗也能展開：帶原文、譯文空白（Workbench 重翻）", () => {
    expect(expandPayload({ kind: "error", message: "x", original: "Hello", target_lang: "zh-TW" })).toEqual({
      original: "Hello",
      translated: "",
      targetLang: "zh-TW",
      origin: null,
      engine: "",
    });
  });

  it("機密卡片沒有原文可帶", () => {
    expect(expandPayload({ kind: "secret" })).toBeNull();
    expect(expandPayload(null)).toBeNull();
  });
});
