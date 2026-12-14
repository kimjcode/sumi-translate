import { describe, expect, it } from "vitest";
import { TRUNCATED_NOTE, truncationNote } from "./truncation";

describe("truncationNote", () => {
  it("截斷時說清楚只翻了前 2,000 字", () => {
    expect(truncationNote(true)).toBe("原文超過 2,000 字，只翻譯了前 2,000 字");
    expect(TRUNCATED_NOTE).not.toContain("（已截斷）");
  });
  it("沒截斷不顯示", () => {
    expect(truncationNote(false)).toBeNull();
  });
});
