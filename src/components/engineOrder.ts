// 翻譯順序（Kim 2026-12-14，D14 修訂）：設定的三選一＋有沒有 key → 實際生效的偏好。
// 與後端 `router::effective_pref` 同一張表（後端決定實際路由；前端只用來顯示說明與按鈕提示）。

import type { EngineOrder, Provider, Settings } from "../services/api";

export type EnginePref = "cloud_first" | "local_first" | "local_only";

export function providerName(provider: Provider): string {
  return provider === "google" ? "Google" : "DeepL";
}

/** 有 key 看目前選的雲端服務（另一個服務的 key 送不出去，不算）。 */
export function hasActiveKey(s: Settings): boolean {
  return s.provider === "google" ? s.google_key_set : s.deepl_key_set;
}

export function effectivePref(order: EngineOrder, hasKey: boolean): EnginePref {
  if (order === "local_only") return "local_only";
  if (order === "auto" && hasKey) return "cloud_first";
  return "local_first";
}

export function prefFromSettings(s: Settings): EnginePref {
  return effectivePref(s.engine_order ?? "auto", hasActiveKey(s));
}

/** Workbench「重新翻譯」按鈕的提示（Q5）：依生效偏好說明按下會用哪個引擎。 */
export function retranslateTooltip(pref: EnginePref, provider: string): string {
  switch (pref) {
    case "cloud_first":
      return `不等停頓，立刻用 ${provider} 翻譯`;
    case "local_first":
      return "不等停頓，立刻用 Apple AI 模型翻譯（與 Apple 翻譯比對）";
    case "local_only":
      return "不等停頓，立刻用 Apple AI 模型翻譯（與 Apple 翻譯比對，只在本機）";
  }
}

/** Workbench 完整翻譯進行中的狀態列文字：雲端優先跑的是雲端服務，不寫「AI」。 */
export function translatingStatus(pref: EnginePref): string {
  return pref === "cloud_first" ? "翻譯中…" : "AI 翻譯中…";
}

// ── 設定頁「翻譯順序」三選一（Kim 2026-12-14）──────────────────────────────

export const ENGINE_ORDER_OPTIONS: { value: EngineOrder; label: string }[] = [
  { value: "auto", label: "自動（建議）" },
  { value: "local_first", label: "本機優先" },
  { value: "local_only", label: "僅限本機" },
];

/** 每個選項底下的白話說明。 */
export function engineOrderHint(order: EngineOrder, provider: string): string {
  switch (order) {
    case "auto":
      return `有 ${provider} API key 時優先用 ${provider}，離線或失敗改用本機；沒有 key 就全部在本機翻`;
    case "local_first":
      return `先用這台 Mac 翻（Apple AI／Apple 翻譯）；本機翻不了（長文、舊系統、缺語言包）才用 ${provider}`;
    case "local_only":
      return "永遠只在這台 Mac 翻，絕不送到雲端；本機翻不了的長文要分段";
  }
}

/** 目前實際怎麼走、剪貼簿文字會不會送出（隱私說明，Q1）。 */
export function engineOrderSummary(order: EngineOrder, hasKey: boolean, provider: string): string {
  switch (effectivePref(order, hasKey)) {
    case "cloud_first":
      return `目前：雲端優先。雙擊 ⌘C 時，剪貼簿文字會送到 ${provider} 翻譯（看起來像密碼或金鑰的內容不會送出）`;
    case "local_first":
      return hasKey
        ? `目前：本機優先。只有本機翻不了時，剪貼簿文字才會送到 ${provider}`
        : "目前：沒有 API key，全部在本機翻譯，剪貼簿文字不會送出";
    case "local_only":
      return "目前：只在本機翻譯，剪貼簿文字不會送出";
  }
}

/** key 欄位旁的說明：填了 key、翻譯順序是「自動」時，剪貼簿文字會先送到雲端。 */
export function keyHint(order: EngineOrder, provider: string): string {
  return order === "auto"
    ? `填入 key 後，「自動」會優先把剪貼簿文字送到 ${provider} 翻譯；不想送出可在「翻譯順序」改成本機優先或僅限本機`
    : `key 只存在 macOS Keychain；翻譯順序見下方「翻譯順序」`;
}

/** DeepL 免費層提醒（Q7：DeepL 免費 key 同樣預設雲端優先，提醒放在翻譯順序旁）。僅限本機不會送出，不提醒。 */
export function deeplFreeNote(provider: Provider, order: EngineOrder): string | null {
  return provider === "deepl" && order !== "local_only"
    ? "DeepL 免費層可能會用送出的文字改善服務；付費 Pro 方案預設不用於訓練"
    : null;
}
