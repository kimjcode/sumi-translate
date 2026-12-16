import { describe, expect, it } from "vitest";
import { showRestartButton } from "./permission";

describe("showRestartButton", () => {
  it("只在 pending 時顯示", () => {
    expect(showRestartButton("pending")).toBe(true);
    expect(showRestartButton("denied")).toBe(false);
    expect(showRestartButton("ready")).toBe(false);
    expect(showRestartButton(null)).toBe(false);
  });
});
