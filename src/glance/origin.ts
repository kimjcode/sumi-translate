// 譯文來源標示（計畫 2.3／2.5）：「AI 譯文」與「Apple 翻譯」分開標示。
export type Origin = "ai" | "ai_unverified" | "apple" | "mt";

/** Glance 標頭顯示的來源名稱。MT 顯示服務名（Google／DeepL）。 */
export function originLabel(origin: Origin, provider: string): string {
  switch (origin) {
    case "ai":
      return "AI 譯文";
    case "ai_unverified":
      return "AI 譯文（未經比對）";
    case "apple":
      return "Apple 翻譯";
    case "mt":
      return provider;
  }
}

/** 沒經比對的 AI 譯文、且原因是缺語言包時的提示（計畫 2.5）。 */
export function packHint(origin: Origin, packMissing: boolean): string | null {
  return origin === "ai_unverified" && packMissing
    ? "下載語言包可啟用比對防線：系統設定 › 一般 › 語言與地區 › 翻譯語言"
    : null;
}

/** 「改用 Apple 翻譯」只在比對過的 AI 譯文顯示（計畫 2.6）；未經比對的 AI 譯文沒有 Apple 譯文可切，隱藏。 */
export function canUseApple(origin: Origin): boolean {
  return origin === "ai";
}
