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
      }),
    ).toEqual({ original: "Hello", translated: "你好", targetLang: "zh-TW" });
  });

  it("翻譯中也能展開：帶原文、譯文空白（Workbench 自己翻）", () => {
    expect(
      expandPayload({ kind: "loading", original: "Hello", truncated: false, target_lang: "zh-TW", provider: "" }),
    ).toEqual({ original: "Hello", translated: "", targetLang: "zh-TW" });
  });

  it("機密、錯誤卡片沒有原文可帶", () => {
    expect(expandPayload({ kind: "secret" })).toBeNull();
    expect(expandPayload({ kind: "error", message: "x" })).toBeNull();
    expect(expandPayload(null)).toBeNull();
  });
});
