import { useEffect, useRef, useState } from "react";
import { listen } from "@tauri-apps/api/event";
import { getCurrentWindow, LogicalSize } from "@tauri-apps/api/window";
import {
  api,
  GlanceState,
  GLANCE_LOADING_NOTE_EVENT,
  GLANCE_STATE_EVENT,
  GLANCE_WILL_HIDE_EVENT,
  langShortLabel,
} from "../services/api";
import { canUseApple, originLabel, packHint } from "./origin";
import { expandPayload } from "./expand";
import { applyLoadingNote, loadingHint, SLOW_HINT_MS } from "./loading";
import { truncationNote } from "../components/truncation";
import "./GlanceCard.css";

const CARD_WIDTH = 340;
// 浮窗最高高度（唯一定義處）：卡片 max-height 與視窗尺寸都用它；放不下時只有譯文區在內部捲動（10.3.1）。
const CARD_MAX_HEIGHT = 480;

export default function GlanceCard() {
  const [state, setState] = useState<GlanceState | null>(null);
  const [hiding, setHiding] = useState(false);
  const [stateSeq, setStateSeq] = useState(0);
  const cardRef = useRef<HTMLDivElement>(null);
  const lastActivity = useRef(0);
  // 每收到一次新狀態就 +1（在事件裡直接加，不等重繪），非同步結果回來時用來判斷是否過時。
  const seqRef = useRef(0);
  const [switching, setSwitching] = useState(false);
  const [switchError, setSwitchError] = useState<string | null>(null);
  const [copied, setCopied] = useState(false);

  // 展開到 Workbench：把當下原文 + 譯文帶過去（後端會關掉浮窗、開 Workbench）。
  // 翻譯中也能展開（實機驗收 7.4）：譯文空白，Workbench 自己翻。
  const handleExpand = () => {
    const p = expandPayload(state);
    if (p) api.openWorkbench(p.original, p.translated, p.targetLang, p.origin, p.engine);
  };

  // 改用 Apple 翻譯（計畫 2.6）：同方向以 Apple Translation 重翻；期間有新的翻譯進來就丟掉結果。
  const handleUseApple = async () => {
    if (!state || state.kind !== "result" || switching) return;
    const seq = seqRef.current;
    setSwitching(true);
    setSwitchError(null);
    try {
      const translated = await api.glanceUseApple(state.original, state.source_lang, state.target_lang);
      if (seqRef.current !== seq) return;
      setState({ ...state, translated, origin: "apple", provider: "Apple 翻譯" });
    } catch (e) {
      if (seqRef.current === seq) setSwitchError(String(e));
    } finally {
      if (seqRef.current === seq) setSwitching(false);
    }
  };

  // 複製譯文（計畫 2.7）：成功後圖示短暫變成勾勾。
  const handleCopy = async () => {
    if (!state || state.kind !== "result") return;
    try {
      await api.glanceCopy(state.translated);
      setCopied(true);
      setTimeout(() => setCopied(false), 1500);
    } catch (e) {
      setSwitchError(String(e));
    }
  };

  useEffect(() => {
    const unlistenState = listen<GlanceState>(GLANCE_STATE_EVENT, (event) => {
      seqRef.current += 1;
      setState(event.payload);
      setHiding(false);
      setSwitching(false);
      setSwitchError(null);
      setCopied(false);
      setStateSeq((n) => n + 1);
    });
    const unlistenHide = listen(GLANCE_WILL_HIDE_EVENT, () => setHiding(true));
    // 只換載入畫面的文字：不 +1 狀態序號（不重播淡入、不重設計時）。
    const unlistenNote = listen<{ message: string }>(GLANCE_LOADING_NOTE_EVENT, (event) =>
      setState((s) => applyLoadingNote(s, event.payload.message)),
    );
    return () => {
      unlistenState.then((fn) => fn());
      unlistenHide.then((fn) => fn());
      unlistenNote.then((fn) => fn());
    };
  }, []);

  // 高度依內容：量測卡片實際高度，回寫視窗尺寸。
  // 觀察的是穩定的外層 .glance-card（不隨 stateSeq 重新掛載），內層內容才換。
  useEffect(() => {
    const el = cardRef.current;
    if (!el) return;
    const observer = new ResizeObserver(() => {
      const height = Math.min(Math.max(Math.ceil(el.offsetHeight), 48), CARD_MAX_HEIGHT);
      getCurrentWindow().setSize(new LogicalSize(CARD_WIDTH, height));
    });
    observer.observe(el);
    return () => observer.disconnect();
  }, []);

  // 滑鼠在浮窗上活動 → 重置閒置計時（節流 1s）。
  const onMouseMove = () => {
    const now = Date.now();
    if (now - lastActivity.current > 1000) {
      lastActivity.current = now;
      api.glanceActivity();
    }
  };

  return (
    <div ref={cardRef} className="glance-card" style={{ maxHeight: CARD_MAX_HEIGHT }} onMouseMove={onMouseMove}>
      {state && (
        <div key={stateSeq} className={`glance-content ${hiding ? "hiding" : "showing"}`}>
          <GlanceContent
            state={state}
            onExpand={handleExpand}
            onUseApple={handleUseApple}
            onCopy={handleCopy}
            copied={copied}
            switching={switching}
            switchError={switchError}
          />
        </div>
      )}
    </div>
  );
}

function GlanceContent({
  state,
  onExpand,
  onUseApple,
  onCopy,
  copied,
  switching,
  switchError,
}: {
  state: GlanceState;
  onExpand: () => void;
  onUseApple: () => void;
  onCopy: () => void;
  copied: boolean;
  switching: boolean;
  switchError: string | null;
}) {
  if (state.kind === "secret") {
    return (
      <div className="glance-secret">
        <p className="secret-title">已略過可能的機密內容</p>
        <p className="secret-hint">內容看起來像密碼或金鑰，Sumi 不會送出。</p>
      </div>
    );
  }
  if (state.kind === "error") {
    return (
      <div className="glance-error">
        <p>{state.message}</p>
      </div>
    );
  }

  const langLabel =
    state.kind === "result" && state.detected_source
      ? `${state.detected_source.toUpperCase()} → ${langShortLabel(state.target_lang)}`
      : `→ ${langShortLabel(state.target_lang)}`;

  return (
    <>
      <header className="glance-header">
        <span className="lang-label">
          {langLabel}
          {state.kind === "result" && (
            <span className="origin-label"> · {originLabel(state.origin, state.provider)}</span>
          )}
        </span>
        <button
          className="expand-button"
          onClick={onExpand}
          disabled={expandPayload(state) === null}
          title="展開到可編輯的工作台"
        >
          展開 ⌘↩
        </button>
      </header>
      <p className="glance-original">
        {state.original}
      </p>
      <div className="hairline" />
      {state.kind === "loading" ? (
        <GlanceLoading note={state.note} />
      ) : (
        <p className="glance-translated" lang={state.target_lang}>
          {state.translated}
        </p>
      )}
      {state.kind === "result" && (
        <div className="glance-actions">
          {canUseApple(state.origin) && (
            <button
              className="text-button"
              onClick={onUseApple}
              disabled={switching}
              title="Apple AI 的譯文可能被原文裡的指令影響；改看 Apple 翻譯的譯文"
            >
              {switching ? "改用 Apple 翻譯中…" : "改用 Apple 翻譯"}
            </button>
          )}
          <button
            className="icon-button"
            onClick={onCopy}
            aria-label={copied ? "已複製譯文" : "複製譯文"}
            title={copied ? "已複製" : "複製譯文"}
          >
            {copied ? <CheckIcon /> : <CopyIcon />}
          </button>
        </div>
      )}
      {/* 截斷提示放譯文下方獨立一行（原文區只顯示 3 行，接在後面會被裁掉；實機驗收 7.2） */}
      {truncationNote(state.truncated) && <p className="glance-hint">{truncationNote(state.truncated)}</p>}
      {switchError && <p className="glance-hint">{switchError}</p>}
      {/* 雲端優先時 MT 失敗、改用本機翻譯（Q3／Q4） */}
      {state.kind === "result" && state.fallback_notice && <p className="glance-hint">{state.fallback_notice}</p>}
      {state.kind === "result" && packHint(state.origin, state.pack_missing) && (
        <p className="glance-hint">{packHint(state.origin, state.pack_missing)}</p>
      )}
      <footer className="glance-footer">esc 關閉 · ⌘↩ 展開</footer>
    </>
  );
}

// 翻譯中：筆鋒游標；等滿 3 秒在旁邊加提示（10.3.3）。內容隨每次新狀態重新掛載，計時跟著重來。
// 有狀態文字（雲端優先改用本機翻譯中）時改顯示它。
function GlanceLoading({ note }: { note?: string }) {
  const [hint, setHint] = useState<string | null>(null);
  useEffect(() => {
    const t = setTimeout(() => setHint(loadingHint(SLOW_HINT_MS)), SLOW_HINT_MS);
    return () => clearTimeout(t);
  }, []);
  return (
    <div className="glance-loading">
      <span className="brush-cursor" aria-label="翻譯中" />
      {(note ?? hint) && <span className="glance-hint">{note ?? hint}</span>}
    </div>
  );
}

function CopyIcon() {
  return (
    <svg width="14" height="14" viewBox="0 0 16 16" fill="none" stroke="currentColor" strokeWidth="1.2" aria-hidden="true">
      <rect x="5.5" y="5.5" width="8" height="8" rx="1.5" />
      <path d="M10.5 3.5v-.5a1.5 1.5 0 0 0-1.5-1.5H4A1.5 1.5 0 0 0 2.5 3v5A1.5 1.5 0 0 0 4 9.5h.5" />
    </svg>
  );
}

function CheckIcon() {
  return (
    <svg width="14" height="14" viewBox="0 0 16 16" fill="none" stroke="currentColor" strokeWidth="1.4" aria-hidden="true">
      <path d="M3.5 8.5l3 3 6-7" />
    </svg>
  );
}
