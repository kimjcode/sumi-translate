// Workbench「反轉方向」（計畫 2.10，D6 修訂 2026-12-13）：配對模式下在兩種目標語言間切換，
// 只覆寫這一次（不改全域設定），關閉重開或帶入新原文時重置回自動判斷。

import type { LangMode, Settings } from "../services/api";

const base = (code: string) => code.split(/[-_]/)[0].toLowerCase();

/** 目前目標的另一邊：目前是「我的語言」就換成對照語言，反之亦然。 */
export function flipTarget(current: string, myLang: string, counterpartLang: string): string {
  return base(current) === base(myLang) ? counterpartLang : myLang;
}

/** 字典／AI 字義的 session 快取鍵：還原後原形＋實際目標語言（反轉後跟著換）。 */
export function dictCacheKey(lemma: string, targetLang: string): string {
  return `${lemma}|${targetLang}`;
}

/** Workbench 用的語言模式與配對（每次開 Workbench 都從設定重新讀，設定頁改的配對才會生效；外部審閱第 3 條）。 */
export function pairingFromSettings(s: Settings): { langMode: LangMode; pair: { my: string; counterpart: string } } {
  return { langMode: s.lang_mode, pair: { my: s.my_lang, counterpart: s.counterpart_lang } };
}
