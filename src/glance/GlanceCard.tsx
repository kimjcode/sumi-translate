import { useEffect, useRef, useState } from "react";
import { listen } from "@tauri-apps/api/event";
import { getCurrentWindow, LogicalSize } from "@tauri-apps/api/window";
import {
  api,
  GlanceState,
  GLANCE_STATE_EVENT,
  GLANCE_PARTIAL_EVENT,
  GLANCE_WILL_HIDE_EVENT,
  langShortLabel,
} from "../services/api";
import "./GlanceCard.css";

const CARD_WIDTH = 340;

export default function GlanceCard() {
  const [state, setState] = useState<GlanceState | null>(null);
  const [hiding, setHiding] = useState(false);
  const [stateSeq, setStateSeq] = useState(0);
  // 串流中的譯文（只在 loading 時顯示；任何新狀態都清掉）。
  const [partial, setPartial] = useState("");
  const cardRef = useRef<HTMLDivElement>(null);
  const lastActivity = useRef(0);

  // 展開到 Workbench：把當下原文 + 譯文帶過去（後端會關掉浮窗、開 Workbench）。
  const handleExpand = () => {
    if (state && state.kind === "result") {
      api.openWorkbench(state.original, state.translated, state.target_lang);
    }
  };

  useEffect(() => {
    const unlistenState = listen<GlanceState>(GLANCE_STATE_EVENT, (event) => {
      setState(event.payload);
      setPartial("");
      setHiding(false);
      setStateSeq((n) => n + 1);
    });
    const unlistenHide = listen(GLANCE_WILL_HIDE_EVENT, () => setHiding(true));
    const unlistenPartial = listen<string>(GLANCE_PARTIAL_EVENT, (event) => setPartial(event.payload));
    return () => {
      unlistenPartial.then((fn) => fn());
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
          <GlanceContent state={state} partial={partial} onExpand={handleExpand} />
        </div>
      )}
    </div>
  );
}

function GlanceContent({
  state,
  partial,
  onExpand,
}: {
  state: GlanceState;
  partial: string;
  onExpand: () => void;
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
        <span className="lang-label">{langLabel}</span>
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
      {state.kind === "loading" && partial ? (
        <p className="glance-translated" lang={state.target_lang}>
          {partial}
          <span className="brush-cursor" aria-label="翻譯中" />
        </p>
      ) : state.kind === "loading" ? (
        <div className="glance-loading">
          <span className="brush-cursor" aria-label="翻譯中" />
        </div>
      ) : (
        <p className="glance-translated" lang={state.target_lang}>
          {state.translated}
        </p>
      )}
      <footer className="glance-footer">esc 關閉 · ⌘↩ 展開</footer>
    </>
  );
}
