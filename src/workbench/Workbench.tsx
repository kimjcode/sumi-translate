import { useCallback, useEffect, useRef, useState } from "react";
import { listen } from "@tauri-apps/api/event";
import {
  api,
  DEF_DONE_EVENT,
  DEF_ERROR_EVENT,
  DEF_TOKEN_EVENT,
  DictionaryEntry,
  LangMode,
  langShortLabel,
  LANG_OPTIONS,
  LlmEvent,
  WbTranslation,
  WORKBENCH_INPUT_EVENT,
  WorkbenchInput,
} from "../services/api";
import DictionaryCard, { DictCardState } from "./DictionaryCard";
import { insertAtSelection, wordAtCaret, sentenceAtCaret } from "./caretText";
import { truncationNote } from "../components/truncation";
import {
  createRetranslateScheduler,
  PREVIEW_DEBOUNCE_MS,
  previewIsFinal,
  RetranslateScheduler,
  shouldApply,
  shouldAutoTranslate,
  sourceFromInput,
  WbMode,
} from "./retranslate";
import { dictCacheKey, flipTarget, pairingFromSettings } from "./direction";
import { Origin, originLabel } from "../glance/origin";
import {
  EnginePref,
  prefFromSettings,
  providerName,
  retranslateTooltip,
  translatingStatus,
} from "../components/engineOrder";
import "./Workbench.css";

const NARROW_BREAKPOINT = 520;

// Session 快取一筆：字典結果（命中）或單一 AI 字義（查無）。done = 可命中（AI 字義已結束）。
interface CacheEntry {
  dictEntry: DictionaryEntry | null;
  dictMiss: boolean;
  fallbackText: string;
  fallbackError: string | null;
  done: boolean; // 命中字典→true；查無→AI 字義結束時 true
}

export default function Workbench() {
  const [original, setOriginal] = useState("");
  const [translated, setTranslated] = useState("");
  const [targetLang, setTargetLang] = useState("zh-TW");
  // 目前譯文的來源標示（計畫 2.9）；null＝沒有譯文（或 Glance 沒帶來源）。
  const [source, setSource] = useState<{ origin: Origin; engine: string; preview: boolean } | null>(null);
  const [langMode, setLangMode] = useState<LangMode>("pairing");
  const [pair, setPair] = useState<{ my: string; counterpart: string } | null>(null);
  // 生效的引擎偏好與雲端服務名（「重新翻譯」提示、狀態列用；實際路由由後端決定）。ref 給 useCallback 內讀最新值。
  const [engine, setEngine] = useState<{ pref: EnginePref; provider: string }>({
    pref: "local_first",
    provider: "Google",
  });
  const engineRef = useRef(engine);
  // 「反轉方向」選定的目標（null＝自動判斷）。ref 給 useCallback 內讀最新值。
  const [override, setOverride] = useState<string | null>(null);
  const overrideRef = useRef<string | null>(null);
  const [status, setStatus] = useState<string>("");
  const [narrow, setNarrow] = useState(false);
  const [card, setCard] = useState<DictCardState | null>(null);

  const rootRef = useRef<HTMLDivElement>(null);
  const originalRef = useRef<HTMLTextAreaElement>(null);
  // 預覽／完整翻譯排程（issues #29）；在 retranslate 定義後建立。
  const schedulerRef = useRef<RetranslateScheduler | null>(null);
  // 編輯版本號：每次改原文 +1；回來的結果版本不是最新就丟掉（重新打字時作廢進行中的 AI 請求）。
  const rev = useRef(0);
  const fullShownRev = useRef<number | null>(null);
  const defSeq = useRef(0);
  // Session 快取：鍵 = 還原後原形 + 語言方向；in-memory，applyInput（關閉再開）時清空。
  const cache = useRef<Map<string, CacheEntry>>(new Map());
  const activeKey = useRef<string | null>(null);

  // 語言模式與配對：每次開 Workbench 都重新讀，設定頁改的配對才會生效（外部審閱第 3 條，issues #6 同源）。
  const loadSettings = () => {
    api.getSettings().then((s) => {
      const { langMode, pair } = pairingFromSettings(s);
      setLangMode(langMode);
      setPair(pair);
      const next = { pref: prefFromSettings(s), provider: providerName(s.provider) };
      engineRef.current = next;
      setEngine(next);
    });
  };

  const applyInput = (input: WorkbenchInput) => {
    loadSettings();
    setOriginal(input.original);
    setTranslated(input.translated);
    setTargetLang(input.target_lang);
    setSource(sourceFromInput(input)); // 從 Glance 帶來的來源照樣標示（10.3.2）
    setOverride(null); // 帶入新原文／重開 → 回到自動判斷（D6 修訂）
    overrideRef.current = null;
    rev.current += 1; // 作廢上一次內容的重翻
    schedulerRef.current?.cancel();
    setStatus("");
    setCard(null); // 清掉上一次殘留的單字卡
    defSeq.current = 0; // 作廢上一次的串流
    cache.current.clear(); // 關閉再開 → 快取清空、重新查
    activeKey.current = null;
    // 游標就緒：空白 ⌘CC 開的空 Workbench 要能直接打字。
    requestAnimationFrame(() => originalRef.current?.focus());
    // Glance 翻譯中／失敗時展開：有原文、沒有譯文 → 自己跑完整翻譯（實機驗收 7.4）。
    if (shouldAutoTranslate(input)) retranslate(input.original, "full");
  };

  // 把 AI 字義完成的內容寫回 session 快取（def done/error 時呼叫）。
  const cacheComplete = (patch: Partial<CacheEntry>) => {
    const key = activeKey.current;
    const existing = cache.current.get(key ?? "");
    if (!key || !existing) return;
    cache.current.set(key, { ...existing, ...patch });
  };

  // 帶入 Glance 的原文 + 譯文：初次掛載讀一次 + 每次展開收事件更新。
  useEffect(() => {
    api.getWorkbenchInput().then((input) => {
      if (input) applyInput(input);
    });
    loadSettings();
    const unInput = listen<WorkbenchInput>(WORKBENCH_INPUT_EVENT, (e) => applyInput(e.payload));
    return () => {
      unInput.then((f) => f());
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  // 自適應斷點：寬度 < 520 → 上下堆疊。
  useEffect(() => {
    const el = rootRef.current;
    if (!el) return;
    const observer = new ResizeObserver(() => setNarrow(el.offsetWidth < NARROW_BREAKPOINT));
    observer.observe(el);
    return () => observer.disconnect();
  }, []);

  // Esc：先關字典卡，再關 Workbench。
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Escape") {
        if (card) setCard(null);
        else api.closeWorkbench();
      }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [card]);

  // 點字典卡以外的地方關閉它（選新字時：mousedown 先關、mouseup 再開新卡）。
  useEffect(() => {
    if (!card) return;
    const onDown = (e: MouseEvent) => {
      if (!(e.target as HTMLElement).closest(".dict-card")) setCard(null);
    };
    document.addEventListener("mousedown", onDown);
    return () => document.removeEventListener("mousedown", onDown);
  }, [card]);

  // 字典查無時的 AI 字義串流（def-* 通道，依 defSeq 過濾）。
  useEffect(() => {
    const unToken = listen<LlmEvent>(DEF_TOKEN_EVENT, (e) => {
      if (e.payload.kind !== "token" || e.payload.seq !== defSeq.current) return;
      const delta = e.payload.delta;
      setCard((c) => (c ? { ...c, fallbackText: c.fallbackText + delta, fallbackStreaming: true } : c));
    });
    const unDone = listen<LlmEvent>(DEF_DONE_EVENT, (e) => {
      if (e.payload.kind !== "done" || e.payload.seq !== defSeq.current) return;
      setCard((c) => {
        if (!c) return c;
        cacheComplete({ fallbackText: c.fallbackText, fallbackError: null, done: true });
        return { ...c, fallbackStreaming: false };
      });
    });
    const unErr = listen<LlmEvent>(DEF_ERROR_EVENT, (e) => {
      if (e.payload.kind !== "error" || e.payload.seq !== defSeq.current) return;
      const message = e.payload.message;
      setCard((c) => {
        if (!c) return c;
        cacheComplete({ fallbackText: c.fallbackText, fallbackError: message, done: true });
        return { ...c, fallbackStreaming: false, fallbackError: message };
      });
    });
    return () => {
      unToken.then((f) => f());
      unDone.then((f) => f());
      unErr.then((f) => f());
    };
  }, []);

  // 回傳結果，讓排程器依預覽是不是最終結果決定要不要送完整翻譯。
  const retranslate = useCallback(
    (text: string, mode: WbMode): Promise<WbTranslation> => {
      const myRev = rev.current;
      if (mode === "full") setStatus(translatingStatus(engineRef.current.pref));
      return api.workbenchTranslate(text, mode, overrideRef.current).then((res: WbTranslation) => {
        if (!shouldApply(mode, myRev, rev.current, fullShownRev.current)) return res;
        if (mode === "full") fullShownRev.current = myRev;
        // 預覽已是最終結果（後端 final、超過上限、機密、空白）：不標「· 預覽」，排程器也不再送完整翻譯。
        const final = mode === "preview" && previewIsFinal(res);
        switch (res.kind) {
          case "ok":
            setTranslated(res.translated);
            setTargetLang(res.target_lang); // 配對模式：反映解析後的方向
            setSource({ origin: res.origin, engine: res.engine, preview: mode === "preview" && !final });
            // 雲端優先退回本機的提示（Q3）＋截斷提示
            setStatus([res.notice, truncationNote(res.truncated)].filter(Boolean).join("　"));
            break;
          case "secret":
            setTranslated("");
            setStatus("已略過可能的機密內容");
            break;
          case "empty":
            setTranslated("");
            setStatus("");
            break;
          case "stale":
            // 已被更新的編輯取代：忽略，不回填（避免舊譯文蓋掉新的）。
            break;
          case "too_long":
            // 超過本機長文上限：預覽與完整翻譯都直接顯示提示，不先閃出預覽譯文。
            setTranslated("");
            setSource(null);
            setTargetLang(res.target_lang);
            setStatus(res.message);
            break;
          case "error":
            // 失敗也更新方向標示（實機驗收 7.3），避免停在舊方向。
            setTargetLang(res.target_lang);
            // 本機優先的預覽失敗（例如沒有 Apple Translation 也沒有 key）不打擾，等停頓後的完整翻譯回報；
            // 雲端優先的單段預覽失敗就是最終結果（後端 final），照樣顯示。
            if (mode === "full" || res.final) setStatus(res.message);
            break;
        }
        return res;
      });
    },
    [],
  );

  if (schedulerRef.current === null) {
    schedulerRef.current = createRetranslateScheduler({
      sendPreview: (text) => retranslate(text, "preview").then(previewIsFinal),
      sendFull: (text) => {
        retranslate(text, "full");
      },
    });
  }
  const scheduler = schedulerRef.current;

  // 排程重翻：先快速預覽，停頓較久再視預覽結果跑 AI。版本號 +1 讓進行中的舊請求作廢。
  const scheduleRetranslate = (value: string, previewDelay: number) => {
    rev.current += 1;
    scheduler.schedule(value, previewDelay);
  };

  const onOriginalChange = (value: string) => {
    setOriginal(value);
    setStatus("");
    scheduleRetranslate(value, PREVIEW_DEBOUNCE_MS);
  };

  const onTargetLangChange = (value: string) => {
    setTargetLang(value);
    api
      .getSettings()
      .then((s) => api.setSettings({ ...s, target_lang: value }))
      .then(() => {
        if (original.trim()) scheduleRetranslate(original, 0);
      });
  };

  // 反轉方向（計畫 2.10）：只覆寫這一次；版本號 +1 讓進行中的舊方向結果作廢，再依新方向重翻。
  const onFlipDirection = () => {
    if (!pair) return;
    const next = flipTarget(targetLang, pair.my, pair.counterpart);
    overrideRef.current = next;
    setOverride(next);
    setTargetLang(next);
    setCard(null); // 字典卡是舊方向的
    setStatus("");
    if (original.trim()) scheduleRetranslate(original, 0);
    else rev.current += 1;
  };

  // 貼上（實機驗收 7.1、10.3.4）：先攔下預設貼上，等後端檢查①剪貼簿有沒有密碼管理器的機密標記、
  // ②這次貼上的片段像不像機密（API key 等沒有標記，規則沿用後端過濾層，前端不另寫）。
  // 擋下 → 不寫進原文框；放行 → 插入目前選區再排程重翻。
  const onOriginalPaste = (e: React.ClipboardEvent<HTMLTextAreaElement>) => {
    e.preventDefault();
    const pasted = e.clipboardData.getData("text/plain");
    if (!pasted) return;
    api.workbenchPasteCheck(pasted).then((blocked) => {
      if (blocked) {
        setStatus("已略過可能的機密內容");
        return;
      }
      const ta = originalRef.current;
      if (!ta) return;
      // 檢查期間使用者可能又動了游標，用當下的選區。
      const next = insertAtSelection(ta.value, pasted, ta.selectionStart, ta.selectionEnd);
      onOriginalChange(next.text);
      requestAnimationFrame(() => ta.setSelectionRange(next.caret, next.caret));
    });
  };

  // 手動「重新翻譯」（Q5，原「AI 翻譯」）：不等停頓，直接跑完整路由。
  const onAiNow = () => {
    if (!original.trim()) return;
    rev.current += 1;
    scheduler.fullNow(original); // 也中斷「等預覽回來」的等待
  };

  // 點選原文一個字 → 詞形還原 → 查 session 快取 → 命中即回；未命中才查 ECDICT / Gemini。
  const onOriginalMouseUp = (e: React.MouseEvent<HTMLTextAreaElement>) => {
    const ta = originalRef.current;
    if (!ta) return;
    const word = wordAtCaret(ta.value, ta.selectionStart, ta.selectionEnd);
    if (!word) return;
    const anchor = { x: e.clientX, y: e.clientY }; // 先抓，避免 async 後事件被回收
    // 只送「該字所在句」而非整個原文框（H2：降低外送量、符合隱私；後端仍會再過機密過濾）。
    const sentence = sentenceAtCaret(ta.value, ta.selectionStart);

    api.dictionaryLookup(word).then(({ entry, lemma }) => {
      const key = dictCacheKey(lemma, targetLang); // 鍵 = 還原後原形 + 實際目標語言（反轉後跟著換）
      activeKey.current = key;
      const hit = cache.current.get(key);

      // 快取命中 → 秒回，不再打 Gemini。
      if (hit && hit.done) {
        setCard({
          word,
          anchor,
          dictEntry: hit.dictEntry,
          dictLoading: false,
          dictMiss: hit.dictMiss,
          fallbackText: hit.fallbackText,
          fallbackStreaming: false,
          fallbackError: hit.fallbackError,
        });
        return;
      }

      // 命中字典：純本地、不打 Gemini。
      if (entry) {
        cache.current.set(key, {
          dictEntry: entry,
          dictMiss: false,
          fallbackText: "",
          fallbackError: null,
          done: true,
        });
        setCard({
          word,
          anchor,
          dictEntry: entry,
          dictLoading: false,
          dictMiss: false,
          fallbackText: "",
          fallbackStreaming: false,
          fallbackError: null,
        });
        return;
      }

      // ECDICT 查無 → Gemini fallback。但 Gemini 是選配：先問後端有沒有設定 key
      // （llmKeySet 只回布林，key 始終留在 Keychain），沒設就不發那個注定失敗的請求，
      // 直接顯示友善提示，避免無聲卡在載入中。
      api.llmKeySet().then((hasKey) => {
        if (activeKey.current !== key) return; // 已被新點擊取代
        if (!hasKey) {
          const message =
            "此字典未收錄；到「設定 → 深度理解（Gemini）」填入 API key 可啟用 AI 補充字義";
          cache.current.set(key, {
            dictEntry: null,
            dictMiss: true,
            fallbackText: "",
            fallbackError: message,
            done: true,
          });
          setCard({
            word,
            anchor,
            dictEntry: null,
            dictLoading: false,
            dictMiss: true,
            fallbackText: "",
            fallbackStreaming: false,
            fallbackError: message,
          });
          return;
        }
        // 有設 key → 照原本流程發單一 AI 字義請求。
        cache.current.set(key, {
          dictEntry: null,
          dictMiss: true,
          fallbackText: "",
          fallbackError: null,
          done: false, // 查無待 AI 字義結束
        });
        setCard({
          word,
          anchor,
          dictEntry: null,
          dictLoading: false,
          dictMiss: true,
          fallbackText: "",
          fallbackStreaming: true,
          fallbackError: null,
        });
        api.geminiDefine(word, sentence, targetLang).then((seq) => {
          defSeq.current = seq;
        });
      });
    });
  };

  const copyTranslation = () => {
    navigator.clipboard.writeText(translated).then(
      () => setStatus("已複製譯文"),
      () => setStatus("複製失敗"),
    );
  };

  return (
    <div ref={rootRef} className="wb-root">
      <header className="wb-toolbar">
        <div className="wb-brand">
          <span className="seal" aria-hidden />
          <span className="wb-wordmark">Sumi</span>
        </div>
        <div className="wb-tools">
          {langMode === "pairing" ? (
            // 配對模式：方向由路由自動決定，顯示解析後的目標（唯讀）。
            <>
              <span
                className="wb-target"
                title={override ? "已手動反轉方向（只限這次）" : "語言配對模式：方向自動決定"}
              >
                → {langShortLabel(targetLang)}
              </span>
              <button
                className="wb-copy"
                onClick={onFlipDirection}
                disabled={!pair}
                aria-pressed={override !== null}
                title="反轉翻譯方向（只限這次，關閉或帶入新原文後回到自動判斷）"
              >
                ⇄
              </button>
            </>
          ) : (
            <select
              value={targetLang}
              onChange={(e) => onTargetLangChange(e.target.value)}
              aria-label="目標語言"
            >
              {LANG_OPTIONS.map((o) => (
                <option key={o.value} value={o.value}>
                  {langShortLabel(o.value)}
                </option>
              ))}
            </select>
          )}
          {source && (
            <span className="wb-provider">
              {originLabel(source.origin, source.engine)}
              {source.preview ? " · 預覽" : ""}
            </span>
          )}
          <button
            className="wb-copy"
            onClick={onAiNow}
            disabled={!original.trim()}
            title={retranslateTooltip(engine.pref, engine.provider)}
          >
            重新翻譯
          </button>
          <button className="wb-copy" onClick={copyTranslation}>
            複製譯文
          </button>
        </div>
      </header>

      <main className={`wb-main ${narrow ? "stacked" : "columns"}`}>
        <section className="wb-pane">
          <label className="wb-pane-label">原文 · 可編輯，點字查詢</label>
          <textarea
            ref={originalRef}
            className="wb-original"
            value={original}
            spellCheck={false}
            onChange={(e) => onOriginalChange(e.target.value)}
            onPaste={onOriginalPaste}
            onMouseUp={onOriginalMouseUp}
          />
        </section>
        <section className="wb-pane">
          <label className="wb-pane-label">譯文</label>
          <div className="wb-translated" lang={targetLang}>
            {translated}
          </div>
        </section>
      </main>

      <footer className="wb-status">{status}</footer>

      {card && <DictionaryCard card={card} onClose={() => setCard(null)} />}
    </div>
  );
}
