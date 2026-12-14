import { describe, expect, it } from "vitest";
import { dictCacheKey, flipTarget, pairingFromSettings } from "./direction";

describe("flipTarget", () => {
  it("在配對的兩種語言間切換", () => {
    expect(flipTarget("zh-TW", "zh-TW", "en")).toBe("en");
    expect(flipTarget("en", "zh-TW", "en")).toBe("zh-TW");
  });
  it("看基底語言（地區碼大小寫不影響）", () => {
    expect(flipTarget("zh", "zh-TW", "en")).toBe("en");
    expect(flipTarget("EN-US", "zh-TW", "en")).toBe("zh-TW");
  });
  it("目前目標不屬於配對時回到我的語言", () => {
    expect(flipTarget("ja", "zh-TW", "en")).toBe("zh-TW");
  });
});

describe("dictCacheKey", () => {
  it("反轉方向後快取鍵跟著換，不會拿到另一個方向的結果", () => {
    expect(dictCacheKey("run", "zh-TW")).not.toBe(dictCacheKey("run", "en"));
    expect(dictCacheKey("run", "en")).toBe(dictCacheKey("run", "en"));
  });
});

describe("pairingFromSettings", () => {
  it("每次開 Workbench 都用設定頁最新的語言配對", () => {
    const base = {
      provider: "google" as const,
      target_lang: "zh-TW",
      double_press_ms: 300,
      idle_close_ms: 6000,
      google_key_set: false,
      deepl_key_set: false,
      gemini_key_set: false,
      engine_order: "auto" as const,
    };
    expect(pairingFromSettings({ ...base, lang_mode: "pairing", my_lang: "zh-TW", counterpart_lang: "en" })).toEqual({
      langMode: "pairing",
      pair: { my: "zh-TW", counterpart: "en" },
    });
    // 設定頁改成 繁中 ⇄ 日文 後重開
    expect(pairingFromSettings({ ...base, lang_mode: "pairing", my_lang: "zh-TW", counterpart_lang: "ja" }).pair).toEqual({
      my: "zh-TW",
      counterpart: "ja",
    });
    expect(pairingFromSettings({ ...base, lang_mode: "fixed", my_lang: "zh-TW", counterpart_lang: "en" }).langMode).toBe("fixed");
  });
});

