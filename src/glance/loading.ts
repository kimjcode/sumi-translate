import type { GlanceState } from "../services/api";

// Glance 翻譯中提示（10.3.3）：看「已經等了多久」，不看字數。慢的原因不只字數，還有方向（中翻英慢）、
// 系統翻譯佇列排隊（issues #24）、雲端網路；用時間判斷全部涵蓋，前端也不必再抄一份路由規則。
// 3 秒大約落在 Apple AI 平常完成的時間之後，一般翻譯不會閃出提示。

export const SLOW_HINT_MS = 3000;

/** 翻譯中等了 elapsedMs 時要顯示的提示；還不到門檻回 null。 */
export function loadingHint(elapsedMs: number): string | null {
  return elapsedMs >= SLOW_HINT_MS ? "翻譯中，較長的內容需要幾秒…" : null;
}

/**
 * 收到翻譯中狀態文字（例如「連不上 Google，改用本機翻譯中…」，review-bridge 20）：
 * 還在翻譯中才補上；結果、錯誤已經出來（文字晚到）就不動。
 */
export function applyLoadingNote(state: GlanceState | null, message: string): GlanceState | null {
  return state?.kind === "loading" ? { ...state, note: message } : state;
}
