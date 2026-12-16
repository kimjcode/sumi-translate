// 呼叫後端的前端封裝。前端絕不直接打第三方 API（架構紅線）。
import { invoke } from "@tauri-apps/api/core";
import type { Origin } from "../glance/origin";
import type { WbMode } from "../workbench/retranslate";

export type Provider = "google" | "deepl";

export type LangMode = "fixed" | "pairing";

// 翻譯順序（Kim 2026-12-14）：自動（有 key 雲端優先、沒 key 本機優先）／本機優先／僅限本機。
export type EngineOrder = "auto" | "local_first" | "local_only";

export interface Settings {
  provider: Provider;
  lang_mode: LangMode;
  target_lang: string;
  my_lang: string;
  counterpart_lang: string;
  double_press_ms: number;
  idle_close_ms: number;
  google_key_set: boolean;
  deepl_key_set: boolean;
  gemini_key_set: boolean;
  engine_order: EngineOrder;
}

export interface WorkbenchInput {
  original: string;
  translated: string;
  target_lang: string;
  // 從 Glance 帶來的譯文來源與引擎（10.3.2）；沒有譯文時是 null／空字串。
  origin: Origin | null;
  engine: string;
}

export type WbTranslation =
  | {
      kind: "ok";
      translated: string;
      detected_source: string | null;
      truncated: boolean;
      target_lang: string;
      origin: Origin;
      engine: string;
      // 這就是最終結果（後端判斷，issues #29）：預覽時代表完整翻譯也只會得到同一個結果；雲端優先的單段預覽也是。
      final: boolean;
      // 雲端優先時 MT 失敗、改用本機翻譯的提示（Q3），例如「連不上 Google，已改用本機翻譯」。
      notice: string | null;
    }
  | { kind: "secret" }
  | { kind: "empty" }
  | { kind: "stale" }
  // 中日韓→拉丁語系超過本機長文上限、又不能送 MT（issues #24）：預覽也直接顯示提示。
  | { kind: "too_long"; message: string; target_lang: string }
  // 失敗也帶解析後的方向，方向標示才不會停在舊值（實機驗收 7.3）。
  // final：完整翻譯、或雲端優先的單段預覽失敗 → 就是最終結果，顯示訊息、不再排第二段。
  | { kind: "error"; message: string; target_lang: string; final: boolean };

export interface DictMeaning {
  part_of_speech: string;
  definitions: string[];
}

export interface DictionaryEntry {
  word: string;
  phonetic: string | null;
  meanings: DictMeaning[];
}

export interface DictLookup {
  entry: DictionaryEntry | null;
  lemma: string; // 還原後的原形（快取鍵用）
}

export const WORKBENCH_INPUT_EVENT = "workbench://input";
// 字典查無 → 單一 AI 字義串流（字典卡唯一的 Gemini 路徑）。
export const DEF_TOKEN_EVENT = "workbench://def-token";
export const DEF_DONE_EVENT = "workbench://def-done";
export const DEF_ERROR_EVENT = "workbench://def-error";

export type LlmEvent =
  | { kind: "token"; seq: number; delta: string }
  | { kind: "done"; seq: number }
  | { kind: "error"; seq: number; message: string };

export type GlanceState =
  | {
      kind: "loading";
      original: string;
      truncated: boolean;
      target_lang: string;
      provider: string;
      // 翻譯中的狀態文字（雲端優先 MT 失敗、改用本機翻譯中），由 GLANCE_LOADING_NOTE_EVENT 補上。
      note?: string;
    }
  | {
      kind: "result";
      original: string;
      translated: string;
      detected_source: string | null;
      truncated: boolean;
      target_lang: string;
      provider: string;
      origin: Origin;
      source_lang: string;
      pack_missing: boolean;
      // 雲端優先時 MT 失敗、改用本機翻譯的提示（Q3）。
      fallback_notice: string | null;
    }
  | { kind: "secret" }
  | { kind: "error"; message: string };

// 輸入監控（後端 `monitor::permission::status`）：denied＝未授權；
// needs_restart＝執行中才授權、還沒收到其他 App 的按鍵（要重開 Sumi）；
// waiting_first_key＝啟動時就有權限、只是還沒收到按鍵（已就緒）；ready＝收到過按鍵。
export type PermissionStatus = "denied" | "needs_restart" | "waiting_first_key" | "ready";

export const GLANCE_STATE_EVENT = "glance://state";
export const GLANCE_WILL_HIDE_EVENT = "glance://will-hide";
// 後端 `pipeline::LOADING_NOTE_EVENT`：只換載入畫面的文字，不換狀態。
export const GLANCE_LOADING_NOTE_EVENT = "glance://loading-note";
// 後端每次顯示設定視窗時送出（lib.rs `SETTINGS_SHOWN_EVENT`），設定頁收到就重查權限狀態。
export const SETTINGS_SHOWN_EVENT = "settings://shown";

export const api = {
  permissionStatus: () => invoke<PermissionStatus>("permission_status"),
  requestPermission: () => invoke<void>("request_permission"),
  openPermissionSettings: () => invoke<void>("open_permission_settings"),
  restartApp: () => invoke<void>("restart_app"),
  glanceActivity: () => invoke<void>("glance_activity"),
  getSettings: () => invoke<Settings>("get_settings"),
  setSettings: (settings: Settings) => invoke<void>("set_settings", { settings }),
  setApiKey: (provider: Provider, key: string) => invoke<void>("set_api_key", { provider, key }),
  apiKeySet: (provider: Provider) => invoke<boolean>("api_key_set", { provider }),
  clearApiKey: (provider: Provider) => invoke<void>("clear_api_key", { provider }),
  setLlmKey: (key: string) => invoke<void>("set_llm_key", { key }),
  llmKeySet: () => invoke<boolean>("llm_key_set"),
  clearLlmKey: () => invoke<void>("clear_llm_key"),
  hideGlance: () => invoke<void>("hide_glance"),
  glanceCopy: (text: string) => invoke<void>("glance_copy", { text }),
  glanceUseApple: (original: string, sourceLang: string, targetLang: string) =>
    invoke<string>("glance_use_apple", { original, sourceLang, targetLang }),
  // Workbench
  openWorkbench: (original: string, translated: string, targetLang: string, origin: Origin | null, engine: string) =>
    invoke<void>("open_workbench", { original, translated, targetLang, origin, engine }),
  getWorkbenchInput: () => invoke<WorkbenchInput | null>("get_workbench_input"),
  closeWorkbench: () => invoke<void>("close_workbench"),
  // 貼上前檢查：剪貼簿機密標記＋貼上片段像不像機密（只回擋／不擋，不回內容；實機驗收 7.1、10.3.4）。
  workbenchPasteCheck: (text: string) => invoke<boolean>("workbench_paste_check", { text }),
  workbenchTranslate: (text: string, mode: WbMode, targetOverride: string | null) =>
    invoke<WbTranslation>("workbench_translate", { text, mode, targetOverride }),
  dictionaryLookup: (word: string) => invoke<DictLookup>("dictionary_lookup", { word }),
  geminiDefine: (word: string, sentence: string, targetLang: string) =>
    invoke<number>("gemini_define", { word, sentence, targetLang }),
};

export const LANG_OPTIONS: { value: string; label: string }[] = [
  { value: "zh-TW", label: "繁體中文（台灣）" },
  { value: "zh-CN", label: "簡體中文" },
  { value: "en", label: "English" },
  { value: "ja", label: "日本語" },
  { value: "ko", label: "한국어" },
];

export function langShortLabel(code: string): string {
  const map: Record<string, string> = {
    "zh-TW": "繁中",
    "zh-CN": "簡中",
    en: "EN",
    ja: "日",
    ko: "韓",
  };
  return map[code] ?? code.toUpperCase();
}
