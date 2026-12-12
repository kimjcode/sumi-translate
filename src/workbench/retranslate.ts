// Workbench 重翻策略（計畫 2.9，Kim 2026-12-13）：
// 打字停 400ms → Apple Translation 快速模式預覽（不跑模型）；
// 停頓較久（AI_IDLE_MS）或手動按鈕 → 完整路由（裝置端模型＋比對）。
// 每次編輯版本號 +1；回來的結果版本不是最新就丟掉，AI 請求因此「重新打字就作廢」。

export type WbMode = "preview" | "full";

export const PREVIEW_DEBOUNCE_MS = 400;
export const AI_IDLE_MS = 1500;

/**
 * 回來的結果要不要顯示。
 * - 版本不是最新（使用者又打字了）→ 丟掉，舊結果不可蓋掉新預覽。
 * - 同一版本已顯示完整譯文 → 預覽不蓋掉它。
 */
export function shouldApply(
  mode: WbMode,
  rev: number,
  currentRev: number,
  fullShownRev: number | null,
): boolean {
  if (rev !== currentRev) return false;
  if (mode === "preview" && fullShownRev === rev) return false;
  return true;
}
