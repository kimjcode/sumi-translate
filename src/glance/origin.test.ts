import { describe, expect, it } from "vitest";
import { canUseApple, originLabel, packHint } from "./origin";

describe("originLabel", () => {
  it("分開標示 AI 譯文與 Apple 翻譯", () => {
    expect(originLabel("ai", "Apple AI")).toBe("Apple AI");
    expect(originLabel("apple", "Apple 翻譯")).toBe("Apple 翻譯");
  });
  it("沒有參照的 AI 譯文標「未經比對」", () => {
    expect(originLabel("ai_unverified", "Apple AI")).toBe("Apple AI（未經比對）");
  });
  it("MT 顯示服務名", () => {
    expect(originLabel("mt", "DeepL")).toBe("DeepL");
  });
});

describe("packHint", () => {
  it("只在未經比對且缺語言包時提示", () => {
    expect(packHint("ai_unverified", true)).toContain("下載語言包可啟用比對防線");
    expect(packHint("ai_unverified", false)).toBeNull();
    expect(packHint("ai", true)).toBeNull();
    expect(packHint("apple", false)).toBeNull();
  });
});

describe("canUseApple", () => {
  it("只有比對過的 AI 譯文提供「改用 Apple 翻譯」", () => {
    expect(canUseApple("ai")).toBe(true);
    expect(canUseApple("ai_unverified")).toBe(false);
    expect(canUseApple("apple")).toBe(false);
    expect(canUseApple("mt")).toBe(false);
  });
});
