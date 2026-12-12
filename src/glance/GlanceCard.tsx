import { useEffect, useRef, useState } from "react";
import { listen } from "@tauri-apps/api/event";
import { getCurrentWindow, LogicalSize } from "@tauri-apps/api/window";
import {
  api,
  GlanceState,
  GLANCE_STATE_EVENT,
  GLANCE_WILL_HIDE_EVENT,
  langShortLabel,
} from "../services/api";
import { canUseApple, originLabel, packHint } from "./origin";
import "./GlanceCard.css";

const CARD_WIDTH = 340;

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

  // 展開到 Workbench：把當下原文 + 譯文帶過去（後端會關掉浮窗、開 Workbench）。
  const handleExpand = () => {
    if (state && state.kind === "result") {
      api.openWorkbench(state.original, state.translated, state.target_lang);
    }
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

  useEffect(() => {
    const unlistenState = listen<GlanceState>(GLANCE_STATE_EVENT, (event) => {
      seqRef.current += 1;
      setState(event.payload);
      setHiding(false);
      setSwitching(false);
      setSwitchError(null);
      setStateSeq((n) => n + 1);
    });
    const unlistenHide = listen(GLANCE_WILL_HIDE_EVENT, () => setHiding(true));
    return () => {
      unlistenState.then((fn) => fn());
      unlistenHide.then((fn) => fn());
    };
  }, []);

  // 高度依內容：量測卡片實際高度，回寫視窗尺寸。
  // 觀察的是穩定的外層 .glance-card（不隨 stateSeq 重新掛載），內層內容才換。
  useEffect(() => {
    const el = cardRef.current;
    if (!el) return;
    const observer = new ResizeObserver(() => {
      const height = Math.min(Math.max(Math.ceil(el.offsetHeight), 48), 480);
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
    <div ref={cardRef} className="glance-card" onMouseMove={onMouseMove}>
      {state && (
        <div key={stateSeq} className={`glance-content ${hiding ? "hiding" : "showing"}`}>
          <GlanceContent
            state={state}
            onExpand={handleExpand}
            onUseApple={handleUseApple}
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
  switching,
  switchError,
}: {
  state: GlanceState;
  onExpand: () => void;
  onUseApple: () => void;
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
          disabled={state.kind !== "result"}
          title="展開到可編輯的工作台"
        >
          展開 ⌘↩
        </button>
      </header>
      <p className="glance-original">
        {state.original}
        {state.truncated && <span className="truncated-mark">（已截斷）</span>}
      </p>
      <div className="hairline" />
      {state.kind === "loading" ? (
        <div className="glance-loading">
          <span className="brush-cursor" aria-label="翻譯中" />
        </div>
      ) : (
        <p className="glance-translated" lang={state.target_lang}>
          {state.translated}
        </p>
      )}
      {state.kind === "result" && canUseApple(state.origin) && (
        <div className="glance-actions">
          <button
            className="text-button"
            onClick={onUseApple}
            disabled={switching}
            title="AI 譯文可能被原文裡的指令影響；改看 Apple 翻譯的譯文"
          >
            {switching ? "改用 Apple 翻譯中…" : "改用 Apple 翻譯"}
          </button>
        </div>
      )}
      {switchError && <p className="glance-hint">{switchError}</p>}
      {state.kind === "result" && packHint(state.origin, state.pack_missing) && (
        <p className="glance-hint">{packHint(state.origin, state.pack_missing)}</p>
      )}
      <footer className="glance-footer">esc 關閉 · ⌘↩ 展開</footer>
    </>
  );
}
