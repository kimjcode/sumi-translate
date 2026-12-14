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
