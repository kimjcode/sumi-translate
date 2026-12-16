import { listen } from "@tauri-apps/api/event";
import { useCallback, useEffect, useState } from "react";
import {
  api,
  LANG_OPTIONS,
  PermissionStatus,
  Provider,
  Settings,
  SETTINGS_SHOWN_EVENT,
} from "../services/api";
import {
  deeplFreeNote,
  ENGINE_ORDER_OPTIONS,
  engineOrderHint,
  engineOrderSummary,
  keyHint,
  providerName,
} from "./engineOrder";
import { shouldKeepPolling, showRestartButton } from "./permission";
import "./SettingsView.css";

export default function SettingsView() {
  const [status, setStatus] = useState<PermissionStatus | null>(null);
  const [checking, setChecking] = useState(false);

  // 立即重查一次（onboarding「重新檢查」按鈕用）。回傳目前狀態。
  const recheck = useCallback(async () => {
    setChecking(true);
    const s = await api.permissionStatus();
    setStatus(s);
    setChecking(false);
    return s;
  }, []);

  // 輪詢到「監聽確實生效」為止：授權後切到設定畫面，但在收到按鍵前持續顯示提醒，
  // 不在需要重開 Sumi 的情況下誤報「已就緒」。
  // main 視窗在 App 啟動時就建立（隱藏）並掛載本元件，隱藏期間 WebKit 可能暫停計時器，
  // 顯示時畫面會停在啟動當下的狀態——所以每次被叫出（後端 SETTINGS_SHOWN_EVENT）、
  // 取得焦點、變為可見時都立即重查，並重新排程輪詢。
  useEffect(() => {
    let cancelled = false;
    let timer: ReturnType<typeof setTimeout> | undefined;
    const refresh = async () => {
      let s: PermissionStatus | null = null;
      try {
        s = await api.permissionStatus();
      } catch {
        // 查詢失敗就維持目前畫面，下一輪再查。
      }
      if (cancelled) return;
      if (s) setStatus(s);
      // 只保留一條輪詢鏈：多個觸發同時進來時，以最後完成的那次排程為準。
      if (timer) clearTimeout(timer);
      timer = shouldKeepPolling(s) ? setTimeout(refresh, 1000) : undefined;
    };
    refresh();
    const onFocus = () => {
      if (!cancelled) refresh();
    };
    const onVisible = () => {
      if (!cancelled && document.visibilityState === "visible") refresh();
    };
    const unlistenShown = listen(SETTINGS_SHOWN_EVENT, onFocus);
    window.addEventListener("focus", onFocus);
    document.addEventListener("visibilitychange", onVisible);
    return () => {
      cancelled = true;
      if (timer) clearTimeout(timer);
      unlistenShown.then((fn) => fn());
      window.removeEventListener("focus", onFocus);
      document.removeEventListener("visibilitychange", onVisible);
    };
  }, []);

  return (
    <main className="settings-root">
      <header className="app-header">
        <span className="seal" aria-hidden />
        <span className="wordmark">Sumi</span>
      </header>
      {status === null ? null : status === "denied" ? (
        <Onboarding recheck={recheck} checking={checking} />
      ) : (
        <>
          {showRestartButton(status) && <RestartNotice />}
          {status === "waiting_first_key" && <ReadyNotice />}
          <SettingsForm />
        </>
      )}
    </main>
  );
}

// needs_restart：執行中才授權、還收不到按鍵。macOS 要重開 Sumi 才生效（使用者在系統提示按了「稍後」時會停在這裡）。
function RestartNotice() {
  return (
    <div className="notice" role="status">
      <p>
        已取得「輸入監控」權限，但要重新啟動 Sumi 才會生效。重新啟動後 Sumi 會留在選單列，到其他 App
        雙擊 ⌘C 試試。
      </p>
      <div className="notice-actions">
        <RestartButton className="primary" />
      </div>
    </div>
  );
}

// waiting_first_key：啟動時就有權限（已重開過），只是還沒收到按鍵——不需要重開，收到第一個按鍵就消失。
function ReadyNotice() {
  return (
    <div className="notice ok" role="status">
      <p>已就緒，到其他 App 雙擊 ⌘C 試試。</p>
    </div>
  );
}

function RestartButton({ className }: { className: string }) {
  const [restarting, setRestarting] = useState(false);
  return (
    <button
      className={className}
      disabled={restarting}
      onClick={() => {
        setRestarting(true);
        api.restartApp();
      }}
    >
      {restarting ? "重新啟動中…" : "重新啟動 Sumi"}
    </button>
  );
}

function Onboarding({
  recheck,
  checking,
}: {
  recheck: () => Promise<PermissionStatus>;
  checking: boolean;
}) {
  const [requested, setRequested] = useState(false);
  const [troubleOpen, setTroubleOpen] = useState(false);
  // 同一程序內授權狀態可能不更新（系統提示按了「稍後」），所以動作過後就給重開按鈕。
  const showRestart = showRestartButton("denied", { requested, troubleOpen });

  const onRecheck = async () => {
    const s = await recheck();
    if (s === "denied") setTroubleOpen(true); // 還是沒過 → 攤開疑難排解
  };

  return (
    <section className="onboarding">
      <h1>讓 Sumi 看得到你的觸發鍵</h1>
      <p>
        Sumi 用全域鍵盤監聽偵測「雙擊 ⌘C」這一個手勢，需要你在系統設定中開啟「輸入監控」。
        這個權限只能聽鍵盤，不能讀你的資料、也不能控制其他 App。
      </p>
      <p>
        Sumi 只聽不攔：不會擋下或改動你的按鍵，也不記錄你輸入的內容；剪貼簿文字只在你雙擊 ⌘C
        時才讀取。
      </p>
      {!requested ? (
        <button
          className="primary"
          onClick={() => {
            api.requestPermission();
            setRequested(true);
          }}
        >
          啟用權限
        </button>
      ) : (
        <>
          <p className="onboarding-followup">
            macOS 27.3 起不一定會跳出詢問視窗。請在剛打開的「輸入監控」頁按＋加入 Sumi 並打開開關（需輸入密碼）。
            回到 Sumi 會自動偵測；沒反應就按「重新檢查」，仍不行請完全結束 Sumi 再重新打開。
          </p>
          <p className="onboarding-followup">
            系統問你要不要「結束並重新打開」時，請按「結束並重新打開」；若按了「稍後」，可以在這裡按「重新啟動 Sumi」。
          </p>
          <div className="onboarding-actions">
            <button className="secondary" onClick={() => api.openPermissionSettings()}>
              打開「系統設定 → 輸入監控」
            </button>
            <button className="secondary" onClick={onRecheck} disabled={checking}>
              {checking ? "檢查中…" : "重新檢查"}
            </button>
            {showRestart && <RestartButton className="primary" />}
          </div>
        </>
      )}

      <details
        className="onboarding-trouble"
        open={troubleOpen}
        onToggle={(e) => setTroubleOpen(e.currentTarget.open)}
      >
        <summary>已經授權了，卻還停在這頁？</summary>
        <p>
          多半是因為這版 Sumi 還沒正式簽章，每次重新打包身分會變，系統設定裡那條「Sumi」可能綁到舊版本。
          <b>切換開關沒用</b>，要整條移除再重授：
        </p>
        <ol>
          <li>系統設定 → 隱私權與安全性 → 輸入監控</li>
          <li>
            選到「Sumi」→ 按 <b>減號（−）整條移除</b>（不是只關開關）
          </li>
          <li>完全結束 Sumi（⌘Q）再重新打開 → 按「啟用權限」，在「輸入監控」頁按＋重新加入 Sumi</li>
          <li>回到這頁按「重新檢查」即可</li>
        </ol>
        <p>
          如果你已經在「輸入監控」打開了 Sumi，但這頁還是沒變（例如系統問要不要「結束並重新打開」時按了「稍後」），
          按「重新啟動 Sumi」就好。
        </p>
        {showRestart && !requested && (
          <div className="onboarding-actions">
            <RestartButton className="primary" />
          </div>
        )}
      </details>
    </section>
  );
}

function SettingsForm() {
  const [settings, setSettings] = useState<Settings | null>(null);
  // 兩個引擎的 key 狀態都先載入（refreshKeyStatus），這樣切到任一引擎都能正確顯示
  // 該引擎的「已設定 / 未設定」與「清除」鈕——這正是要修掉的 bug。
  const [keyStatus, setKeyStatus] = useState<Record<Provider, boolean>>({
    google: false,
    deepl: false,
  });
  // 單一 key 欄位：永遠只顯示「當前啟用引擎」那一把。
  const [keyDraft, setKeyDraft] = useState("");
  const [keyMessage, setKeyMessage] = useState("");
  const [pendingDeepl, setPendingDeepl] = useState(false);
  const [geminiSet, setGeminiSet] = useState(false);
  const [geminiDraft, setGeminiDraft] = useState("");
  const [geminiMessage, setGeminiMessage] = useState("");

  const refreshKeyStatus = useCallback(async () => {
    const [google, deepl, gemini] = await Promise.all([
      api.apiKeySet("google"),
      api.apiKeySet("deepl"),
      api.llmKeySet(),
    ]);
    setKeyStatus({ google, deepl });
    setGeminiSet(gemini);
  }, []);

  useEffect(() => {
    api.getSettings().then(setSettings);
    refreshKeyStatus();
  }, [refreshKeyStatus]);

  if (!settings) return null;

  const apply = async (patch: Partial<Settings>) => {
    const next = { ...settings, ...patch };
    setSettings(next);
    try {
      await api.setSettings(next);
    } catch (e) {
      setKeyMessage(String(e));
    }
  };

  const activeProvider = settings.provider;

  // 切換引擎時重置 draft / 訊息，避免把為某引擎輸入的 key 帶到另一個引擎。
  const switchProvider = (provider: Provider) => {
    setKeyDraft("");
    setKeyMessage("");
    apply({ provider });
  };

  // 對「當前啟用引擎」存 key。
  const saveKey = async () => {
    try {
      await api.setApiKey(activeProvider, keyDraft);
      setKeyDraft("");
      setKeyMessage("已存入 macOS Keychain");
      refreshKeyStatus();
    } catch (e) {
      setKeyMessage(String(e));
    }
  };

  // 對「當前啟用引擎」清 key（要刪某把就切到那個引擎，那時它的「清除」鈕就會出現）。
  const clearKey = async () => {
    try {
      await api.clearApiKey(activeProvider);
      setKeyMessage("已從 Keychain 移除");
      refreshKeyStatus();
    } catch (e) {
      setKeyMessage(String(e));
    }
  };

  const saveGeminiKey = async () => {
    try {
      await api.setLlmKey(geminiDraft);
      setGeminiDraft("");
      setGeminiMessage("已存入 macOS Keychain");
      refreshKeyStatus();
    } catch (e) {
      setGeminiMessage(String(e));
    }
  };

  const clearGeminiKey = async () => {
    await api.clearLlmKey();
    setGeminiMessage("已從 Keychain 移除");
    refreshKeyStatus();
  };

  return (
    <div className="settings-form">
      <section>
        <h2>翻譯引擎</h2>
        <div className="radio-row">
          <label>
            <input
              type="radio"
              name="provider"
              checked={activeProvider === "google" && !pendingDeepl}
              onChange={() => {
                setPendingDeepl(false);
                switchProvider("google");
              }}
            />
            Google（預設）
          </label>
          <label>
            <input
              type="radio"
              name="provider"
              checked={activeProvider === "deepl" || pendingDeepl}
              onChange={() => {
                if (activeProvider !== "deepl") setPendingDeepl(true);
              }}
            />
            DeepL
          </label>
        </div>
        {pendingDeepl && (
          <div className="notice" role="alert">
            <p>
              DeepL <strong>免費層</strong>可能會用你送出的文字改善服務；付費 Pro
              方案預設不用於訓練。Google 付費 API 不會用內容訓練，因此為預設。
            </p>
            <div className="notice-actions">
              <button
                className="primary"
                onClick={() => {
                  setPendingDeepl(false);
                  switchProvider("deepl");
                }}
              >
                了解，切換到 DeepL
              </button>
              <button className="secondary" onClick={() => setPendingDeepl(false)}>
                留在 Google
              </button>
            </div>
          </div>
        )}

        {/* 單一 key 欄位，跟著當前啟用引擎走。狀態 / 儲存 / 清除全用 activeProvider，
            切到 DeepL 時若 DeepL 已有 key，就會顯示「已設定」+「清除」。 */}
        <div className="field">
          <label htmlFor="api-key">
            {activeProvider === "google" ? "Google" : "DeepL"} API key
            <span className={`key-status ${keyStatus[activeProvider] ? "ok" : ""}`}>
              {keyStatus[activeProvider] ? "已設定" : "未設定"}
            </span>
          </label>
          <div className="key-row">
            <input
              id="api-key"
              type="password"
              value={keyDraft}
              placeholder="貼上 API key（只存入 macOS Keychain）"
              onChange={(e) => setKeyDraft(e.target.value)}
              onKeyDown={(e) => {
                if (e.key === "Enter" && keyDraft.trim()) saveKey();
              }}
            />
            <button className="primary" disabled={!keyDraft.trim()} onClick={saveKey}>
              儲存
            </button>
            {keyStatus[activeProvider] && (
              <button className="secondary" onClick={clearKey}>
                清除
              </button>
            )}
          </div>
          <p className="field-hint">{keyHint(settings.engine_order, providerName(activeProvider))}</p>
          {keyMessage && <p className="field-message">{keyMessage}</p>}
        </div>
      </section>

      {/* 翻譯順序三選一（Kim 2026-12-14，D14 修訂）：說明預設行為與剪貼簿會不會送到雲端。 */}
      <section>
        <h2>翻譯順序</h2>
        <div className="radio-col">
          {ENGINE_ORDER_OPTIONS.map((o) => (
            <label key={o.value}>
              <input
                type="radio"
                name="engine-order"
                checked={settings.engine_order === o.value}
                onChange={() => apply({ engine_order: o.value })}
              />
              <span>
                <span className="radio-title">{o.label}</span>
                <span className="radio-hint">{engineOrderHint(o.value, providerName(activeProvider))}</span>
              </span>
            </label>
          ))}
        </div>
        <p className="field-hint">
          {engineOrderSummary(settings.engine_order, keyStatus[activeProvider], providerName(activeProvider))}
        </p>
        {deeplFreeNote(activeProvider, settings.engine_order) && (
          <p className="field-hint">{deeplFreeNote(activeProvider, settings.engine_order)}</p>
        )}
      </section>

      <section>
        <h2>深度理解（Gemini）</h2>
        <div className="field">
          <label htmlFor="gemini-key">
            Gemini API key
            <span className={`key-status ${geminiSet ? "ok" : ""}`}>
              {geminiSet ? "已設定" : "未設定"}
            </span>
          </label>
          <div className="key-row">
            <input
              id="gemini-key"
              type="password"
              value={geminiDraft}
              placeholder="字典查無時的 AI 字義用，只存入 macOS Keychain"
              onChange={(e) => setGeminiDraft(e.target.value)}
              onKeyDown={(e) => {
                if (e.key === "Enter" && geminiDraft.trim()) saveGeminiKey();
              }}
            />
            <button className="primary" disabled={!geminiDraft.trim()} onClick={saveGeminiKey}>
              儲存
            </button>
            {geminiSet && (
              <button className="secondary" onClick={clearGeminiKey}>
                清除
              </button>
            )}
          </div>
          <p className="field-hint">
            字典查詢免 key（本地 ECDICT，離線、零外送）；只有字典查無時的 AI 字義才用 Gemini。
          </p>
          {geminiMessage && <p className="field-message">{geminiMessage}</p>}
        </div>
      </section>

      <section>
        <h2>語言</h2>
        <div className="radio-row">
          <label>
            <input
              type="radio"
              name="lang-mode"
              checked={settings.lang_mode === "pairing"}
              onChange={() => apply({ lang_mode: "pairing" })}
            />
            語言配對（雙向）
          </label>
          <label>
            <input
              type="radio"
              name="lang-mode"
              checked={settings.lang_mode === "fixed"}
              onChange={() => apply({ lang_mode: "fixed" })}
            />
            固定目標語言
          </label>
        </div>

        {settings.lang_mode === "pairing" ? (
          <>
            <div className="pairing-row">
              <div className="field">
                <label htmlFor="my-lang">我的語言</label>
                <select
                  id="my-lang"
                  value={settings.my_lang}
                  onChange={(e) => apply({ my_lang: e.target.value })}
                >
                  {LANG_OPTIONS.map((o) => (
                    <option key={o.value} value={o.value}>
                      {o.label}
                    </option>
                  ))}
                </select>
              </div>
              <span className="pairing-swap" aria-hidden>
                ⇄
              </span>
              <div className="field">
                <label htmlFor="counterpart-lang">對照語言</label>
                <select
                  id="counterpart-lang"
                  value={settings.counterpart_lang}
                  onChange={(e) => apply({ counterpart_lang: e.target.value })}
                >
                  {LANG_OPTIONS.map((o) => (
                    <option key={o.value} value={o.value}>
                      {o.label}
                    </option>
                  ))}
                </select>
              </div>
            </div>
            <p className="field-hint">
              對照語言來源 → 翻成我的語言；我的語言來源 → 翻成對照語言；其他外語 →
              翻成我的語言。來源由翻譯引擎自動偵測，不需反轉鈕。
            </p>
          </>
        ) : (
          <div className="field">
            <label htmlFor="target-lang">目標語言</label>
            <select
              id="target-lang"
              value={settings.target_lang}
              onChange={(e) => apply({ target_lang: e.target.value })}
            >
              {LANG_OPTIONS.map((o) => (
                <option key={o.value} value={o.value}>
                  {o.label}
                </option>
              ))}
            </select>
            <p className="field-hint">永遠翻成這個語言；來源由翻譯引擎自動偵測。</p>
          </div>
        )}
      </section>

      <section>
        <h2>觸發與浮窗</h2>
        <div className="field">
          <label htmlFor="double-press">雙擊 ⌘C 時間窗（毫秒）</label>
          <input
            id="double-press"
            type="number"
            min={100}
            max={1500}
            step={50}
            value={settings.double_press_ms}
            onChange={(e) => {
              const v = Number(e.target.value);
              if (v >= 100 && v <= 1500) apply({ double_press_ms: v });
            }}
          />
        </div>
        <div className="field">
          <label htmlFor="idle-close">浮窗閒置自動關閉（秒）</label>
          <input
            id="idle-close"
            type="number"
            min={2}
            max={60}
            step={1}
            value={Math.round(settings.idle_close_ms / 1000)}
            onChange={(e) => {
              const v = Number(e.target.value) * 1000;
              if (v >= 2000 && v <= 60000) apply({ idle_close_ms: v });
            }}
          />
        </div>
        {/* 資安審查 M3 方案 ⑤：⌘↩ 只聽不攔，會穿透到前景 App */}
        <p className="field-hint">
          浮窗出現時按 ⌘↩ 可展開到工作台。Sumi 只聽不攔，原本的 App 也會收到同一個 ⌘↩：游標停在郵件或聊天輸入框時可能把訊息送出，這時請改點浮窗上的「展開」。
        </p>
      </section>

      <footer className="settings-footer">
        在任何 App 反白文字後快速按兩次 ⌘C，譯文會出現在游標附近。
      </footer>
    </div>
  );
}
