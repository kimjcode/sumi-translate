// Glance 展開到 Workbench 要帶的內容（實機驗收 7.4）：有結果帶原文＋譯文＋來源（10.3.2）；
// 翻譯中與失敗時也能展開，帶原文、譯文空白、沒有來源，由 Workbench 自己翻。機密卡片沒有原文可帶。
import type { GlanceState } from "../services/api";
import type { Origin } from "./origin";

export function expandPayload(state: GlanceState | null): {
  original: string;
  translated: string;
  targetLang: string;
  origin: Origin | null;
  engine: string;
} | null {
  if (!state) return null;
  switch (state.kind) {
    case "result":
      return {
        original: state.original,
        translated: state.translated,
        targetLang: state.target_lang,
        origin: state.origin,
        engine: state.provider,
      };
    case "loading":
    case "error":
      return { original: state.original, translated: "", targetLang: state.target_lang, origin: null, engine: "" };
    default:
      return null;
  }
}
