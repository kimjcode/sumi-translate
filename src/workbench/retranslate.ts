// Workbench 重翻策略（計畫 2.9，Kim 2026-12-13）：
// 打字停 400ms → Apple Translation 快速模式預覽（不跑模型）；
// 停頓較久（AI_IDLE_MS）或手動按鈕 → 完整路由（裝置端模型＋比對）。
// 每次編輯版本號 +1；回來的結果版本不是最新就丟掉，AI 請求因此「重新打字就作廢」。

import type { WbTranslation, WorkbenchInput } from "../services/api";
import type { Origin } from "../glance/origin";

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
 * 預覽回來後，停頓 1.5 秒的完整翻譯還要不要跑（外部審閱第 1 補充、第 2 條，Kim 2026-12-14；issues #29）。
 * - 譯文：看後端的 `final`（MT 回傳、或長文翻繁中時完整翻譯也只跑同一個快速模式）
 *   → 這就是最終結果，取消完整翻譯，也不標「· 預覽」。
 * - 超過本機長文上限／機密／空白：完整翻譯也是同樣結果 → 取消。
 * - 雲端優先（Q2）：「預覽」就是完整路由，成功或失敗後端都標 `final`，不跑 1.5 秒的第二段。
 * 手動按「重新翻譯」不受影響（它自己會跑完整翻譯）。
 */
export function previewIsFinal(res: WbTranslation): boolean {
  switch (res.kind) {
    case "ok":
    case "error": // 雲端優先的單段預覽失敗也是最終結果（Q2）
      return res.final;
    case "too_long":
    case "secret":
    case "empty":
      return true;
    default:
      return false;
  }
}

export interface RetranslateScheduler {
  /** 原文改了：作廢進行中的排程，previewDelay 後送預覽、AI_IDLE_MS 後視預覽結果送完整翻譯。 */
  schedule(text: string, previewDelay: number): void;
  /** 手動「重新翻譯」：中斷計時與等待，直接送完整翻譯。 */
  fullNow(text: string): void;
  /** 作廢進行中的排程（帶入新內容時）。 */
  cancel(): void;
}

/**
 * 預覽／完整翻譯排程器（issues #29）：完整翻譯不和預覽賽跑。
 * - 1.5 秒到期時同版本的預覽已回來：最終結果 → 不送；不是 → 送。
 * - 1.5 秒到期時預覽還在飛：等它回來再決定。回來是最終結果 → 不送；失敗／過時／不是最終 → **立刻**送
 *   （不再等 1.5 秒）。所以同一段文字最多送 MT 一次，後端也不會因完整翻譯先送出而把預覽標成過時。
 * - 再次編輯或手動「重新翻譯」：舊的計時與等待一律作廢。
 * `sendPreview` 回傳「預覽是不是最終結果」；rejected 視同不是。
 */
export function createRetranslateScheduler(deps: {
  sendPreview: (text: string) => Promise<boolean>;
  sendFull: (text: string) => void;
}): RetranslateScheduler {
  let gen = 0;
  let previewTimer: ReturnType<typeof setTimeout> | undefined;
  let fullTimer: ReturnType<typeof setTimeout> | undefined;

  const reset = () => {
    gen += 1;
    clearTimeout(previewTimer);
    clearTimeout(fullTimer);
  };

  return {
    schedule(text, previewDelay) {
      reset();
      const myGen = gen;
      // 這一版預覽的狀態：pending＝還沒送或還在飛；final＝回來且是最終結果；done＝回來但不是。
      let preview: "pending" | "final" | "done" = "pending";
      let fullDue = false;
      previewTimer = setTimeout(() => {
        deps
          .sendPreview(text)
          .catch(() => false)
          .then((isFinal) => {
            if (gen !== myGen) return;
            preview = isFinal ? "final" : "done";
            if (fullDue && !isFinal) deps.sendFull(text);
          });
      }, previewDelay);
      fullTimer = setTimeout(() => {
        if (gen !== myGen) return;
        if (preview === "pending") fullDue = true; // 等預覽回來再決定
        else if (preview === "done") deps.sendFull(text);
      }, AI_IDLE_MS);
    },
    fullNow(text) {
      reset();
      deps.sendFull(text);
    },
    cancel: reset,
  };
}

/**
 * Workbench 開啟時的來源標示（10.3.2）：Glance 帶來譯文與來源就照樣標示（不加「· 預覽」）；
 * 翻譯中／失敗時展開、空白 Workbench 沒有譯文 → 不標示。
 */
export function sourceFromInput(
  input: WorkbenchInput,
): { origin: Origin; engine: string; preview: boolean } | null {
  if (input.origin === null || input.translated === "") return null;
  return { origin: input.origin, engine: input.engine, preview: false };
}

/**
 * 開 Workbench 時要不要自動跑完整翻譯（實機驗收 7.4）：Glance 還在翻譯中或失敗時展開，
 * 帶過來的是「有原文、沒有譯文」，Workbench 要自己翻，否則譯文區一直空白。
 */
export function shouldAutoTranslate(input: { original: string; translated: string }): boolean {
  return input.original.trim() !== "" && input.translated === "";
}
