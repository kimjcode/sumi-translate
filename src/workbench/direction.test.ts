import { describe, expect, it } from "vitest";
import { dictCacheKey, flipTarget } from "./direction";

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
