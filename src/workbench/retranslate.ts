// Workbench 重翻策略（計畫 2.9，Kim 2026-12-13）：
// 打字停 400ms → Apple Translation 快速模式預覽（不跑模型）；
// 停頓較久（AI_IDLE_MS）或手動按鈕 → 完整路由（裝置端模型＋比對）。
// 每次編輯版本號 +1；回來的結果版本不是最新就丟掉，AI 請求因此「重新打字就作廢」。

import type { WbTranslation } from "../services/api";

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

/**
 * 預覽回來後，停頓 1.5 秒的完整翻譯還要不要跑（外部審閱第 1 補充、第 2 條，Kim 2026-12-14）。
 * - 預覽已由 MT 回傳：完整翻譯也只會打同一個 MT（舊系統、缺語言包、中日韓→拉丁語系 >500 字＋有 key、手動 MT）
 *   → 這就是最終結果，取消完整翻譯，也不標「· 預覽」。
 * - 超過本機長文上限／機密／空白：完整翻譯也是同樣結果 → 取消。
 * 手動按「AI 翻譯」不受影響（它自己會跑完整翻譯）。
 */
export function previewIsFinal(res: WbTranslation): boolean {
  switch (res.kind) {
    case "ok":
      return res.origin === "mt";
    case "too_long":
    case "secret":
    case "empty":
      return true;
    default:
      return false;
  }
}

/**
 * 開 Workbench 時要不要自動跑完整翻譯（實機驗收 7.4）：Glance 還在翻譯中或失敗時展開，
 * 帶過來的是「有原文、沒有譯文」，Workbench 要自己翻，否則譯文區一直空白。
 */
export function shouldAutoTranslate(input: { original: string; translated: string }): boolean {
  return input.original.trim() !== "" && input.translated === "";
}
