// Glance 展開到 Workbench 要帶的內容（實機驗收 7.4）：有結果帶原文＋譯文；
// 翻譯中也能展開，帶原文、譯文空白，由 Workbench 自己翻。機密／錯誤卡片沒有原文可帶。
import type { GlanceState } from "../services/api";

export function expandPayload(
  state: GlanceState | null,
): { original: string; translated: string; targetLang: string } | null {
  if (!state) return null;
  switch (state.kind) {
    case "result":
      return { original: state.original, translated: state.translated, targetLang: state.target_lang };
    case "loading":
      return { original: state.original, translated: "", targetLang: state.target_lang };
    default:
      return null;
  }
}
