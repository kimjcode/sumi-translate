import { describe, expect, it } from "vitest";
import type { Settings } from "../services/api";
import {
  deeplFreeNote,
  effectivePref,
  ENGINE_ORDER_OPTIONS,
  engineOrderHint,
  engineOrderSummary,
  keyHint,
  prefFromSettings,
  retranslateTooltip,
  translatingStatus,
} from "./engineOrder";

const base: Settings = {
  provider: "google",
  lang_mode: "pairing",
  target_lang: "zh-TW",
  my_lang: "zh-TW",
  counterpart_lang: "en",
  double_press_ms: 350,
  idle_close_ms: 6000,
  google_key_set: false,
  deepl_key_set: false,
  gemini_key_set: false,
  engine_order: "auto",
};

describe("effectivePref（與後端 effective_pref 同一張表）", () => {
  it("自動：有 key 雲端優先、沒 key 本機優先", () => {
    expect(effectivePref("auto", true)).toBe("cloud_first");
    expect(effectivePref("auto", false)).toBe("local_first");
  });
  it("本機優先、僅限本機不看 key", () => {
    for (const k of [true, false]) {
      expect(effectivePref("local_first", k)).toBe("local_first");
      expect(effectivePref("local_only", k)).toBe("local_only");
    }
  });
  it("key 看目前選的服務；DeepL key 同樣雲端優先（Q7）", () => {
    expect(prefFromSettings({ ...base, google_key_set: true })).toBe("cloud_first");
    expect(prefFromSettings({ ...base, provider: "deepl", deepl_key_set: true })).toBe("cloud_first");
    expect(prefFromSettings({ ...base, provider: "deepl", google_key_set: true })).toBe("local_first");
  });
});

describe("重新翻譯按鈕（Q5）", () => {
  it("提示依生效偏好說明用哪個引擎", () => {
    expect(retranslateTooltip("cloud_first", "Google")).toBe("不等停頓，立刻用 Google 翻譯");
    expect(retranslateTooltip("cloud_first", "DeepL")).toContain("DeepL");
    expect(retranslateTooltip("local_first", "Google")).toContain("Apple AI");
    expect(retranslateTooltip("local_only", "Google")).toContain("只在本機");
  });
  it("雲端優先時狀態列不寫「AI」", () => {
    expect(translatingStatus("cloud_first")).toBe("翻譯中…");
    expect(translatingStatus("local_first")).toBe("AI 翻譯中…");
  });
});

describe("設定頁翻譯順序說明", () => {
  it("三個選項，自動是預設建議", () => {
    expect(ENGINE_ORDER_OPTIONS.map((o) => o.value)).toEqual(["auto", "local_first", "local_only"]);
    expect(ENGINE_ORDER_OPTIONS[0].label).toContain("建議");
  });
  it("選項說明帶入目前選的服務名", () => {
    expect(engineOrderHint("auto", "DeepL")).toContain("DeepL");
    expect(engineOrderHint("local_first", "Google")).toContain("Google");
    expect(engineOrderHint("local_only", "Google")).toContain("絕不送到雲端");
  });
  it("目前狀態講清楚剪貼簿會不會送出", () => {
    expect(engineOrderSummary("auto", true, "Google")).toContain("剪貼簿文字會送到 Google");
    expect(engineOrderSummary("auto", false, "Google")).toContain("不會送出");
    expect(engineOrderSummary("local_first", true, "DeepL")).toContain("只有本機翻不了時");
    expect(engineOrderSummary("local_first", false, "Google")).toContain("不會送出");
    for (const k of [true, false]) expect(engineOrderSummary("local_only", k, "Google")).toContain("不會送出");
  });
  it("key 欄位旁說明：自動時填 key 會優先送雲端", () => {
    expect(keyHint("auto", "Google")).toContain("優先把剪貼簿文字送到 Google");
    expect(keyHint("local_only", "Google")).not.toContain("送到");
  });
  it("DeepL 免費層提醒放在翻譯順序旁；僅限本機或 Google 不顯示", () => {
    expect(deeplFreeNote("deepl", "auto")).toContain("免費層");
    expect(deeplFreeNote("deepl", "local_first")).not.toBeNull();
    expect(deeplFreeNote("deepl", "local_only")).toBeNull();
    expect(deeplFreeNote("google", "auto")).toBeNull();
  });
});
