# Issues — 缺陷紀錄

修 bug 時維護這份清單。與 `decisions.md` 分工：
- **issues.md** = 壞了什麼、怎麼修的（缺陷）。
- **decisions.md** = 為什麼這樣設計（決策）。

**格式：每筆四欄，精簡可掃，不要寫成冗長 debug 日記。**
**流程：先寫症狀與懷疑 → 隔離變因確認根因 → 再動手。**（別被表象帶著去改架構。）

---

## P0 / Glance

### 1. 浮窗只顯示英文、沒有譯文
- **症狀**：浮窗正常出現，但只顯示原文、翻譯一直沒回來。
- **根因**：reqwest 0.13 的 `system-proxy` feature 在 macOS 上讓請求靜默卡死。
- **修法**：移除 system-proxy，改直連。
- **狀態**：Fixed

### 2. keyring 不可用
- **症狀**：讀取 Keychain 的 key 時 crate 行為異常。
- **根因**：keyring v4 已變成純範例 crate。
- **修法**：改用 keyring v3。
- **狀態**：Fixed

### 3. 過濾層誤殺正常內容
- **症狀**：檔案路徑 `/Users/.../x.pdf`、連字號詞 `Pre-trained` 被當成機密內容跳過。
- **根因**：通用密碼規則太寬鬆。
- **修法**：URL/路徑先判；密碼樣式須同時含數字＋符號＋字母。
- **狀態**：Fixed

### 4. 閃退 ＋ 狂跳密碼（兩個獨立 bug，非單一表象）
- **症狀**：浮窗閃退、且不斷跳 Keychain 密碼，一度懷疑是「搶焦點 / accessory」。
- **根因**：其實是兩個無關的 bug——(a) ResizeObserver 凍結視窗高度；(b) Keychain 對未簽章的 dev binary 每次讀都跳密碼。與 focus/accessory 無關。
- **修法**：(a) 修 ResizeObserver 凍高度；(b) dev 限定問題、簽章後消失，README 已註記。
- **狀態**：Fixed
- **教訓**：先隔離變因再動架構——被表象帶去改 accessory，繞了一圈才找到真兇。
## P1 / Workbench

### 5. 展開只有第一次成功，第二次失效
- **症狀**：Glance 按「展開」第一次正常開 Workbench，關掉後再展開就沒反應。
- **根因**：用原生紅色關閉鈕關 Workbench 時，Tauri 預設**銷毀**視窗；第二次 `show()` 找不到視窗。
- **修法**：攔截 `CloseRequested` → `prevent_close()` + 隱藏，視窗保留供下次再 show。
- **狀態**：Fixed

### 6. 展開不帶入當下內容、殘留上一次單字卡
- **症狀**：開 Workbench 第一次空白、第二次顯示上一次內容；上次點的單字卡會殘留。
- **根因**：Workbench 視窗啟動時掛載一次、之後只 show/hide，React 不重新掛載，`getWorkbenchInput()` 只在啟動跑一次。
- **修法**：`open_workbench` 每次發 `workbench://input` 事件推當下內容；前端收到就更新內容並清掉殘留單字卡。
- **狀態**：Fixed

### 7. 字典卡 Gemini 回 HTTP 404
- **症狀**：文法/語境段顯示「Gemini 回了錯誤（HTTP 404）」。
- **根因**：model `gemini-2.0-flash` 在現行 API/該 key 上找不到（2.0 應已退役）。
- **修法**：改 `gemini-2.5-flash`；並把 API 錯誤訊息浮上 UI（404 body 會列可用 model），便於再調整。
- **狀態**：Fixed（待實機確認 2.5-flash 可用）

### 8. 句尾無標點時，點左半邊空白會展開最後一個字
- **症狀**：原文句尾沒有標點時，點原文欄空白處會誤開最後一個字的字卡。
- **根因**：textarea 點空白／行尾時游標吸附到文字結尾；句尾是字母就被 wordAtCaret 抓成最後一個字（有標點時結尾非字母才剛好倖免）。
- **修法**：純點擊時要求游標右側是字母（真的點在字上）；點空白/行尾/空格不查。
- **狀態**：Fixed

### 9. Glance 浮窗被 Dock／螢幕邊緣切掉
- **症狀**：游標靠近螢幕下緣（或邊緣）時，浮窗被 Dock 蓋住、顯示不完整；短譯文也一樣。
- **根因**：定位用 `monitor_from_point(cursor)` 取螢幕，但它底層用 CGDisplayBounds（logical 點），而 `cursor_position` 給的是 physical 像素；Retina（2x）上座標對不上 → 回 `None` → 整段夾邊界邏輯被跳過 → 浮窗毫無邊界保護。另外原本用 `monitor.size()`（全螢幕）而非可視工作區。
- **修法**：改自己用 `available_monitors()`（position/size 皆 physical）比對找游標所在螢幕；用其 `work_area()`（已扣 Dock/選單列）夾邊界，近底時往游標上方開。
- **狀態**：Fixed

### 10. Glance 上按 ⌘↩ 沒反應
- **症狀**：Glance 浮窗顯示「展開 ⌘↩」，但按 ⌘↩ 無作用（只能用滑鼠點「展開」鈕）。
- **根因**：Glance 是 non-activating panel、`canBecomeKeyWindow=false`，永遠拿不到鍵盤焦點，前端收不到 keydown（同 Esc 的處境）。當時也根本沒有任何 ⌘↩ handler。
- **修法**：跟 Esc 一樣在全域 event tap 攔截——`KEYCODE_RETURN` + ⌘ flag + Glance 顯示中才觸發，不註冊系統 global-shortcut（只在浮窗顯示時生效，不影響別處的 ⌘↩）。後端在顯示 Result 時記下可展開內容供 tap 取用。
- **狀態**：Fixed

### 11. 字典卡查無時同字發兩個 Gemini 請求 → 503／變慢／內容自相矛盾
- **症狀**：點 ECDICT 查無的字，字典卡上段（AI 字義）與下段（文法/語境）各打一次 Gemini，常見 503、變慢，且上下兩段對同一字說法不一致。
- **根因**：原設計「上段字典 + 下段逐字 Gemini 語意」，查無時上段 fallback 與下段語意是兩個獨立 Gemini 請求。
- **修法**：移除下段逐字 Gemini 整段，字典卡只留字典；查無只發單一 AI 字義請求，並對 503/429/網路錯誤短退避重試 ≤2 次（尚未串出 token 時）。
- **狀態**：Fixed

### 12. 設定視窗關掉後叫不回來（正式版）
- **症狀**：build 出來的正式版，第一次開設定頁、關掉後，再點 App icon 叫不出設定。
- **根因**：兩個都中——(a) main（設定）視窗沒有 close handler，Tauri 預設關閉鈕**整個銷毀**視窗（同 #5）；(b) 點 Dock icon（applicationShouldHandleReopen）沒綁「重新顯示設定」。銷毀後又沒有重開入口 → 叫不回來。
- **修法**：(a) main 視窗 `CloseRequested` → `prevent_close()` + 隱藏（關閉=隱藏不銷毀）；(b) 在 run loop 處理 `RunEvent::Reopen` → 顯示並聚焦 main 視窗。之後做選單列時也能從那裡叫出。
- **狀態**：Fixed

### 13. 正式版輔助使用權限「開著卻沒用」、卡在 onboarding
- **症狀**：`npm run tauri build` 的正式版，系統設定裡輔助使用顯示 Sumi 已開，但 App 仍停在授權頁、`AXIsProcessTrusted()` 回 false；切換開關／重啟無效。
- **根因**：release 是 **ad-hoc 簽章**（`TeamIdentifier not set`、`flags=adhoc,linker-signed`），TCC 對未正式簽章 app 綁 binary 的 **cdhash**；每次重打包 cdhash 變，系統設定那條「Sumi」綁到舊 cdhash，對不上現在的 binary。**只切換開關不會重綁**。
- **修法（B：未簽章現實的緩解，非根治）**：onboarding 加「重新檢查」鈕 + 回到視窗自動重查 + 疑難排解（教使用者**整條移除（−）再重授**，不是切換開關）。根治需 Apple Developer ID 簽章＋公證（cdhash 不再隨打包變動、授權跨打包穩定保留）；**目前刻意暫不做，理由見 [decisions.md D10](decisions.md)**。
- **狀態**：Mitigated（根治＝正式簽章；暫緩屬決策，見 D10）

## 資安修正第一批（feature/security-fixes · 對應 audit-20260618.md）

### 14. Google MT 的 API key 可能被寫進 log（H1 · 紅線）
- **症狀**：Google 路徑發生連線層錯誤（逾時／斷網／DNS／TLS）時，reqwest 錯誤 Display 會帶上完整請求 URL；key 放在 query string（`?key=AIza…`）→ 整把金鑰隨 `log::warn!` 進 log。
- **根因**：Google Translation v2 把 key 放 URL query（`mt.rs:61`），且 `ProviderError::Network` 直接吃 `e.to_string()`，再被 pipeline 的 warn log 輸出。違反紅線「任何 log 不可含 key」。
- **修法**：(b 為主) key 改放 header `X-Goog-Api-Key`，URL 永不含 key；(a) 新增 `providers::redact_secrets`，在所有 `ProviderError::Network` 建構點把 `key=<value>` 遮成 `key=REDACTED`（mt.rs Google/DeepL、llm.rs send/chunk），根治「未來任何 reqwest error 進 log」。
- **狀態**：Fixed（手動驗證：拔網路翻一次，log 不含 key）

### 15. 字典 fallback 繞過機密過濾、且送整個原文框（H2 · 紅線）
- **症狀**：在 Workbench 貼含密碼/token 的設定/log，點任一生字 → 後端不過濾就把該字 + **整個原文框**送 Gemini。
- **根因**：`gemini_define` 入口沒有 `filter::classify`（重翻路徑有、字典路徑漏了）；前端 `sentence = ta.value` 送整段。
- **修法**：`gemini_define` 進入點先 `filter::classify(&sentence)`，命中 `Secret` → 回「已略過可能的機密內容」、不送出；前端改送「該字所在句」（`sentenceAtCaret`，以句界＋換行切，讓機密那行被獨立後過濾才命中）。
- **狀態**：Fixed（手動驗證：含密碼樣式點字不送、顯示已略過；正常文字只送該句）

### 16. event tap 被系統停用後無聲失效（M1）
- **症狀**：callback 太慢或使用者操作讓系統停用 tap 後，雙擊 ⌘C 靜默死掉直到重啟 App。
- **根因**：`TapDisabledByTimeout | TapDisabledByUserInput` 只 `log::warn!`，未 re-enable。`with_enabled` 不把 tap 交給 callback，拿不到 mach port 重啟。
- **修法**：改手動建 tap（`new_unchecked`）保留 `CFMachPort`；收到 disabled 事件就 `CGEventTapEnable(port, true)` 就地重啟（自綁公開 C 函式，不新增 crate）。
- **狀態**：Fixed（這兩種 disable 重啟可靠；未另做 tray 通知，若日後 re-enable 仍失效再補降級提示）
- **註（曾誤判）**：「輸入 Gemini/MT key 密碼後 Workbench 視窗跳掉」一度被懷疑是此 re-enable 造成，後查證**未簽章正式版（無本批改動）同樣會跳**，且「跳 ⟺ 密碼框出現、key 快取後不跳」→ 是 Keychain 密碼框（ad-hoc 簽章 binary）的既有焦點行為，與 M1 無關，同 #13／D10 成因。

### 17. workbench_translate 無請求序號 → 連續編輯可能顯示舊譯文（M2）
- **症狀**：原文 debounce 後每次獨立 await，網路慢時較早送出、較晚回的請求會用過時譯文蓋掉新的。
- **根因**：`run_mt` 無序號/取消（對照 Glance 的 `request_seq`）。
- **修法**：`WorkbenchState` 加 `mt_seq: AtomicU64`；`workbench_translate` 領序號、await 回來非最新就回新增的 `WbTranslation::Stale`，前端忽略不回填。
- **狀態**：Fixed

### 18. Gemini 串流無 idle timeout → 串到一半 stall 會無限等（M3）
- **症狀**：首 token 後連線 stall，AI 字義永遠停在「串流中」，不 done 不 error。
- **根因**：`llm_client` 只設 `connect_timeout`，刻意不設整體 timeout（對），但也沒有任何 read/idle timeout。
- **修法**：`llm_client` 加 `read_timeout(20s)`（reqwest 0.13 內建，每次讀重置）；保留整體不限時，stall 逾時轉 `Network` 錯誤。
- **狀態**：Fixed

### 19. 沒設 Gemini key 時，字典查無永遠卡在載入中（無聲失敗）
- **症狀**：沒設定 Gemini key（選配）時，點一個 ECDICT 查無的字 → 字典卡一直轉圈、AI 字義永遠跑不出來。
- **根因**：查無一律走 Gemini fallback。`gemini_define` 雖在無 key 時同步 emit `def-error`，但前端是在 `geminiDefine().then` 裡才寫入 `defSeq.current`；同步 emit 的 error 早於 seq 更新送達，被 `seq !== defSeq.current` 過濾掉 → spinner 不收。等於對「合理的沒設選配」情境用最糟的失敗方式（同 M3 無聲卡住壞味道）。
- **修法**：查無要走 fallback 前，前端先呼叫後端 `llm_key_set`（既有 command，只回布林、key 留 Keychain，不違反「key 不回前端」紅線）。沒設 key → 不發 `geminiDefine`、直接在字典卡顯示「此字典未收錄；到『設定 → 深度理解（Gemini）』填入 API key 可啟用 AI 補充字義」並存入 session 快取（done）。有設 key → 照原流程串流，行為不變。命中字典完全不受影響（本地、不問 key）。
- **狀態**：Fixed（`tsc --noEmit`、`cargo test --lib` 全綠；手動驗證待實機）

## 友善化與 key 管理（feature/key-error-and-delete）

### 20. key 設錯時露出原始 API 錯誤（開發者訊息給了使用者）
- **症狀**：MT / Gemini key 打成無效值翻譯 → 浮窗顯示 `Google 回了錯誤（HTTP 400）：API key not valid. Please pass a valid API key.`，使用者看不懂、不知怎麼辦。
- **根因**：`ProviderError::user_message_named` 的 `Api` catch-all 直接把服務端 `message` + HTTP code 串進訊息；且無效 key 在 Google/Gemini 回的是 **HTTP 400**（非 401/403），不落在既有的認證 arm，掉進 catch-all 露原文。
- **修法**：依錯誤類型轉友善繁中、不露原始字串/HTTP code——新增 `is_auth_error()`（401/403，或 400+「api key not valid」訊息）→「{name} API key 無效 — 請到設定檢查或重新貼上」；429/503 →「服務暫時忙碌」；連線類 →「連不上 {name} — 請檢查網路後再試一次」；其他未知 → 通用「暫時無法使用」。Gemini 路徑改傳 name=`Gemini`（卡片已標「AI 字義 · Gemini」）。友善訊息完全不帶 `message`，故不可能夾帶 key。
- **狀態**：Fixed（`cargo test --lib` 新增 6 個案例全綠；驗證友善訊息不含 HTTP code / 原始英文 / key）
- **取捨註**：原 #7 曾刻意把 404 body（可用 model 列表）浮上 UI 供診斷；本次依需求改為「不露原始訊息」，診斷資訊只留 `log::warn`（dev log，內容為服務端錯誤、非 key）。

### 21. 非啟用引擎的 MT key 找不到刪除入口
- **症狀**：平常用 Google、之前試 DeepL 留了 key 的人，找不到刪 DeepL key 的入口（清除鈕只在「當前啟用引擎有 key」時出現、且只清當前引擎）。
- **根因**：純 UI 問題——key 欄位綁 `activeProvider`，單一 draft/狀態/清除鈕。後端 `set_api_key`/`clear_api_key`/`api_key_set` 本就 per-provider、功能正常。
- **修法**：設定頁改成「上方選引擎、下方兩個引擎各一個 key 區塊」，各有 draft/狀態/儲存/清除，彼此獨立；不論啟用哪個都能設定/清除任一把。啟用中的引擎標「使用中」。key 仍只存 Keychain，UI 只顯示「已設定/未設定」，不回傳 key 值。
- **狀態**：Fixed（`tsc --noEmit` 綠；手動驗證待實機）

## Spike · Apple 裝置端模型（spike/apple-translation）

### 22. 裝置端模型把原文照抄或改寫成原語言當「譯文」
- **症狀**：實驗版（`SUMI_EXPERIMENT_ENGINE=fm`）翻韓文、印地文段落時，Glance 標「KO → 繁中」，譯文欄卻是原文或韓文改寫；再按一次因快取仍是原文。
- **根因**：第一次 ⌘C 的預熱呼叫了不帶前綴的 `LanguageModelSession.prewarm()`；用這種預熱過的 session 翻譯，長段落幾乎都不翻。根因探測（4 段文字 × 預熱與否 × 2 種提示 × 4 次）：不預熱 32/32 正常、預熱 5/32 正常；單獨腳本再細分：事先建 session 不預熱正常、`prewarm(promptPrefix:)` 正常，只有無前綴 `prewarm()` 出錯（等 2 秒再送也一樣）。CLI 先前的預熱測試沒重現，推測是沒用到預熱好的 session（第一題預熱來不及放好、第二題又被「10 秒內最多預熱一次」擋掉），未另外驗證。
- **修法**：預熱改成 `prewarm(promptPrefix:)`，前綴與實際送出的提示開頭一致（`fmPromptPrefix`）。修正後同組探測 64/64 正常。另保留 `looks_untranslated` 防呆（輸出空白、等於原文、或目標語言文字比例過低 → 改走 Apple Translation），log 記輸入／輸出字數與比例、不記內容。
- **狀態**：Fixed（CLI 探測 64/64；待 Kim 實機確認）

## Apple 本機引擎（feature/apple-engine）

### 23. 設最低系統 12.0 後 release 打包失敗（proc-macro 載入失敗）
- **症狀**：`tauri.conf.json` 加 `"minimumSystemVersion": "12.0"` 後，`npm run tauri build` 在 `zerofrom`／`serde`／`derive_more` 等報 `can't find crate for zerofrom_derive`、`cannot determine resolution for the import`；`cargo test --lib`（debug）正常。
- **根因**：tauri CLI 依 `minimumSystemVersion` 以 `MACOSX_DEPLOYMENT_TARGET=12.0` 編譯；本機 rustc 1.96 在部署目標 ≥12.0 時編出的 proc-macro dylib 載入失敗。隔離測試（全新 target 目錄、只編 `zerofrom`）：10.13、11.0 正常；12.0、13.0、14.0 失敗。另外 cargo 不追蹤這個環境變數，編壞的 proc-macro 會留在 `target/release` 被沿用，拿掉設定後也要 `cargo clean --release` 才會好。
- **修法**：不用 `minimumSystemVersion`；改放 `src-tauri/Info.plist`（Tauri 會合併進產生的 Info.plist）寫 `LSMinimumSystemVersion 12.0`，由系統擋下 12.0 以下。二進位部署目標維持預設（arm64 為 11.0），Swift static lib 仍以 macOS 12 為目標編譯。已驗證打包後 Info.plist 為 12.0、Translation／FoundationModels 為 weak link、codesign 通過。
- **狀態**：Fixed（打包驗證；舊版 macOS 實機擋下行為待驗證）

### 24. 長文改走 Apple Translation 後仍逾時，且拖慢下一則
- **症狀**：實機評估（2026-12-14，M4、接電源）中，超過 AI 長文上限、改走 Apple Translation（highFidelity）的長文有 4 則逾時，沒 MT key 時使用者只看到錯誤：中→英 989 字（上限 7.95 秒）、1,035 字（8.2 秒），中→英與英→繁中各一則 2,000 字（10 秒）。英→繁中 1,083／1,660／2,000 字分別花 4.7／6.1／7.5 秒，都在時限內。逾時後緊接的 2 則短文（112–173 字）lowLatency 也 4 秒逾時，其中 1 則因此沒有參照、顯示成「AI 譯文（未經比對）」；第 3 則恢復正常。用電池那輪結果相同，與睡眠無關。
- **懷疑**：Apple Translation 逾時是 `engine_timeout`（3 秒＋每字 5 ms，最少 4 秒、最多 10 秒）對中→英太緊：實測中→英 highFidelity 約每字 12 ms（304 字 3.8 秒）。逾時只是 Sumi 不再等，系統仍在背景翻完那段長文，後面的請求排在它後面。
- **根因**：**系統的 Apple Translation 服務一次只處理一個請求，跨 session、跨策略、跨語言對、跨行程都排在同一條隊伍**。Sumi 逾時只是不再等，系統仍把那段長文翻完；在那之前任何短文都排在它後面。
  - 實機重現（2026-12-14，M4、接電源、caffeinate；`live_eval contention`／`probe`）：一段 2,050 字中文 highFidelity 翻英文在背景跑，實際 20.7 秒翻完（約每字 10 ms）。第 10 秒模擬 Sumi 逾時後送短句探針（各 4 秒時限）：
    - 長文進行中逾時的探針：
      - ① 已快取 session 的 lowLatency
      - ② 全新 session（沒用過的 en→ja）
      - ④ 另一個獨立行程的 lowLatency（連續 4 次）
    - 長文翻完前約 0.2–0.6 秒送出、排在它後面的 ③ highFidelity、④ 都在長文翻完約 1.4 秒後回來（耗時 1.6–1.9 秒）。
    - 長文翻完後 ①②④ 立刻恢復（23–263 ms）。恢復時間＝長文實際翻完的時間。
  - 程式分析排除 Sumi 自己卡住：
    - session 依（策略, 來源, 目標）分開快取。
    - `SessionCache` actor 不跨 `await`。
    - Rust 端每次呼叫各自 `recv_timeout`，沒有共用執行緒或鎖。
    - `FM_BUSY` 只管模型。
    - Swift 端逾時確實沒取消 Task；系統會不會因取消而停下沒測。
  - **取消實驗**（2026-12-14，接電源、caffeinate）：
    - 設定：同一段 2,050 字中翻英 highFidelity，第 10.4–10.6 秒取消。每輪 1 次對照＋3 種取消方式各 2 輪：`Task.cancel()`、`TranslationSession.cancel()`、兩者都做。
    - 取消後每秒送短句：同行程已快取的 lowLatency，另一個行程的 lowLatency。
    - **取消沒讓系統提早停**，7 輪都一樣：
      - 長文照原本時間在 20.5–21.7 秒結束。`Task.cancel()` 只讓 Swift 端在那時候拋 `CancellationError`；`session.cancel()` 完全沒作用（照樣回譯文）。
      - 取消後的短句在長文結束前一律 4 秒逾時，結束後立刻恢復（25–84 ms），和不取消的對照輪相同。
    - 結論：Sumi 端加取消無法縮短排隊，只能少送或縮短要排的長文。實驗工具是 repo 外的臨時 Swift 程式，正式流程沒改。
  - 推論：其他 App 同時使用系統翻譯（例如 Safari 翻譯網頁）一樣會讓 Sumi 排隊。
- **修法**（Kim 2026-12-14 部分拍板）：
  - 已做：長文跳過 AI 且**目標繁中**時改用 lowLatency 顯示（英翻繁中快速模式可接受、技術文件較準）。lowLatency 不支援的語言對（如法文）改 highFidelity 並記住；逾時直接回報、不再排一段 highFidelity。
  - 已做：繁中後處理刪掉全形標點後的半形空白（快速模式常見）。
  - 已做（Kim 2026-12-14 拍板）：**中／日／韓 → 英文等拉丁語系**依本機判斷後的實際方向分流，Glance 與 Workbench 統一。
    - ≤ 300 字：裝置端模型。
    - 301–500 字：Apple Translation highFidelity。
    - > 500 字：
      - 「自動」模式＋有 Google／DeepL key：直接走 MT。
      - 沒有 key，或手動鎖定 Apple（有 key 也不送雲端）：不送任何引擎，直接提示「超過本機長文上限（500 字），請分段處理，或於設定填入 API Key 解鎖」。
      - 手動指定 MT：照 MT 規則。
    - 其他方向不變，2,000 字截斷不變。
    - 設定頁手動引擎（2.1）還沒做，App 目前一律「自動」；手動鎖定 Apple 先由路由參數（`EnginePref::Apple`）分流，有單元測試。
  - 已做：**Workbench 打字預覽絕不送 highFidelity**。
    - 只送 lowLatency；不支援（或已記住不支援）、逾時就沒有預覽，等停頓 1.5 秒或按「AI 翻譯」的完整翻譯。原本不支援時會改送 highFidelity。
    - 預覽也先判斷長度與方向：超過上限又不能送 MT 時直接回提示，不先閃出預覽譯文。
- **狀態**：Fixed（修法全部定案；待 Kim 實機驗證）

### 25. Workbench 貼上沒檢查密碼管理器的機密標記
- **症狀**：實機驗收 2.8 時，在密碼 App 按「複製密碼」後雙擊 ⌘C，只開出空白 Workbench。
- **根因**：
  - 這次雙擊沒有產生新複製，照設計開空白 Workbench，密碼沒有被讀取。
  - 真正的缺口在 Workbench 手動 ⌘V：Workbench 只看文字特徵，不看剪貼簿標記。一般長相的密碼會被當成普通文字，有 key 時會送 MT。
  - Kim 實測（2026-12-14）：Apple 內建「密碼」App 複製出來的只有 `public.utf8-plain-text`、`NSStringPboardType`，**沒有** Concealed／Transient 標記，和一般文字無法區分，只能靠文字特徵。
- **修法**：
  - Workbench 貼上時先 `preventDefault`。
  - 後端 `workbench_paste_marked_secret` 檢查標記，只回有／沒有，不讀內容。
  - 有標記：不寫進原文框，顯示「已略過可能的機密內容」。沒有標記：插入目前選區再重翻。
  - 這道防線對 1Password／Bitwarden 等會加標記的密碼管理器有效。
  - 補強（2026-12-14，10.3.4）：實機貼 API key 時「有提示，但 key 還在框裡」（沒有標記，要等送出前的全文檢查才擋）。指令改名 `workbench_paste_check`，依序檢查標記與**這次貼上的片段** `filter::classify == Secret`，任一命中就不寫入原文框。只抓「整段就是一把金鑰」（D3）；句子裡夾 key 照 D3／D11 不擋。
- **狀態**：Fixed（待實機驗證）

### 26. #24 改走 highFidelity 後，Apple Translation 逾時沒跟著放寬
- **症狀**：剛好 500 字的中文翻英文（沒有 key），Glance 與 Workbench 都逾時。
  - Workbench 逾時後，方向標示仍停在「→ 繁中」。
  - 按 ⇄ 反轉成同語言後，跳出「尚未設定 Google API key」。
- **根因**：
  - 逾時公式（3 秒＋每字 5 ms）沒分策略，500 字只等 5.5 秒；中翻英 highFidelity 每字約 10–12 ms。
  - Workbench 只在成功時更新方向標示。
  - 同語言照 D14 交給 MT，沒有 key 就報「尚未設定 key」。
- **修法**：
  - highFidelity 逾時改成 3 秒＋每字 15 ms，上限 12 秒（`apple_translation_timeout`）；lowLatency 不變。
  - 失敗時也回傳解析後的方向，Workbench 照樣更新方向標示。
  - 同語言又不能送 MT（沒有 key，或鎖定 Apple）時，改顯示「原文已經是{目標語言}，不需要翻譯」，Glance 與 Workbench 一致。
- **狀態**：Fixed（待實機驗證）

### 27. Glance 翻譯中按 ⌘↩ 沒反應
- **症狀**：雙擊 ⌘C 後，Glance 還在翻譯中就按 ⌘↩，Workbench 打不開。
- **根因**：只有翻譯結果出來後才設可展開內容（翻譯中與失敗時都清掉），前端的「展開」按鈕也只在有結果時能按。
- **修法**：
  - 翻譯中與失敗時也設可展開內容：帶原文、譯文空白，目標語言用已解析的方向，否則用設定預設值。
  - 展開按鈕在翻譯中也能按。
  - Workbench 收到「有原文、沒有譯文」時自動跑完整翻譯。
  - 注意：Glance 那筆翻譯仍在系統佇列（#24），Workbench 第一次可能稍慢。
- **狀態**：Fixed（待實機驗證）

### 28. Glance 看不到截斷提示
- **症狀**：複製約 3,300 字的英文雙擊 ⌘C，Glance 完全看不到「（已截斷）」；譯文停在半句，容易誤以為漏翻或壞掉。
- **根因**：「（已截斷）」接在原文段落最後面，但 Glance 原文區只顯示 3 行（`-webkit-line-clamp: 3`），超過 2,000 字的原文一定超過 3 行，提示永遠被裁掉。這是 P0 的舊問題。
- **修法**：截斷提示移到譯文下方獨立一行，寫「原文超過 2,000 字，只翻譯了前 2,000 字」；Workbench 的「（已截斷）」也改成同一句（`components/truncation.ts`）。
  - 補強（2026-12-14，10.3.1）：長譯文會把截斷提示與底部提示擠出 480 高的視窗（各區最大高度合計約 536）。改成卡片最高 480（`CARD_MAX_HEIGHT` 唯一定義）、內部 flex 直排，只有譯文區縮小並在內部捲動，其他各行固定不縮。
- **狀態**：Fixed（待實機驗證）

### 29. Workbench 貼長文，1.5 秒後又翻一次（#14）
- **症狀**：有 key 時在 Workbench 貼 2,000 字，預覽出來後 1.5 秒狀態列又閃「AI 翻譯中…」，標示從「Apple 翻譯 · 預覽」變成「Apple 翻譯」，譯文一字不差。
- **根因**：
  - A（log 已確認）：英翻繁中超過 AI 上限時，完整翻譯跳過模型、改跑快速模式（#24），和預覽是同一個呼叫；前端 `previewIsFinal` 只認得 MT／超過上限／機密／空白，認不出這種「預覽就是最終結果」，多排一次系統翻譯佇列。
  - B（由程式推得）：中翻英超過 500 字＋有 key 時預覽走 Google。完整翻譯固定在 1.5 秒送出、會讓後端序號（`mt_seq`）把還在飛的預覽標成過時；Google 只要超過約 1.1 秒才回，預覽被丟掉、取消不了完整翻譯 → 同一段送 Google 兩次。
- **修法**：
  - 後端：預覽結果 `WbTranslation::Ok` 加 `final`，由路由層判斷（`router::preview_final`）：MT 回傳，或「長文跳過 AI、目標繁中」完整翻譯也只跑快速模式 → true；完整翻譯一律 true。
  - 前端：`previewIsFinal` 改看 `final`；計時與等待抽成排程器（`retranslate.ts` `createRetranslateScheduler`）。1.5 秒到期時同版本預覽還在飛就等它回來：最終結果 → 不送；失敗／過時／不是最終 → 立刻送；再次編輯或手動「AI 翻譯」→ 舊等待作廢。同一版本最多送 MT 一次，完整翻譯也不會再搶先把預覽標成過時。
  - 測試：vitest 假計時器（預覽快／慢 × 最終／非最終、失敗、打字作廢、手動中斷）；Rust 預覽 `final` 判定。
- **狀態**：Fixed（待實機驗證：貼**中文**超過 500 字，先確認右上角是「→ EN」）

### 30. macOS 27.3 要求 Sumi「覆蓋系統與 App 防護」，權限範圍過大
- **症狀**：升級 macOS 27.3 後，原「輔助使用」變成「覆蓋系統與 App 防護」，按「啟用權限」不再跳系統框，只出現在「最近要求」；授權頁警告可讀取訊息、郵件、照片、所有輸入。
- **根因**：Sumi 以 `AXIsProcessTrusted` 當鍵盤監聽的守門條件，但實際只用 ListenOnly 的 CGEventTap，不需要 Accessibility；27.3 把 Accessibility 改成整機控制等級的權限。只聽不攔的鍵盤監聽歸「輸入監控」（`kTCCServiceListenEvent`）。
- **修法**（D15）：
  - `monitor/accessibility.rs` 改名 `permission.rs`：守門改 `CGPreflightListenEventAccess`、要求改 `CGRequestListenEventAccess`（`extern "C"`，不新增 crate）。沒權限時 tap 仍建立成功、只是收不到鍵盤，所以一律看 preflight。
  - 「啟用權限」＝要求權限＋打開「輸入監控」頁（`Privacy_ListenEvent`），文案說明 27.3 不一定跳框、要按＋加入 Sumi。
  - `permission_status` 三態（denied／pending／ready）：權限已給但監聽還沒收到其他 App 的按鍵時，設定頁提醒可能要重開 Sumi，不誤報已就緒。log 新增只記一次的 `first keyboard event received after listener start`（不含鍵碼）。
  - M3（⌘↩ 會穿透到前景 App）：只聽不攔擋不下，Kim 拍板保留 ⌘↩＋設定頁與 README 加穿透提醒（方案 ⑤），快捷鍵選項記進 backlog。
  - 實測（Kim 2026-12-16，macOS 27.3）：授權後**一定要重開 Sumi** 才收得到其他 App 的按鍵。macOS 會自己跳提示「直到結束前無法監控鍵盤輸入」，有「結束並重新打開」與「稍後」；按「稍後」時 preflight 已回 true、listener 已啟動，但收不到按鍵（停在 pending）。因此設定頁在 pending 時加「重新啟動 Sumi」按鈕（`restart_app` → `AppHandle::restart()`），onboarding 提醒系統詢問時按「結束並重新打開」。
  - 實測二（Kim 2026-12-16，`f472474`）：① 停在 onboarding 沒有重開按鈕——系統詢問時按「稍後」，同一程序內 preflight 一直不轉 true（推測結果被快取），停在 denied，但按鈕只在 pending 出現、文案卻叫人按它 → onboarding 在按過「啟用權限」或展開「已經授權了，卻還停在這頁？」後也顯示按鈕（`showRestartButton(status, {requested, troubleOpen})`）。② 重開後設定頁仍顯示過時的 pending 提醒——main 視窗啟動時就建立（隱藏）並掛載設定頁，當下拿到 pending；後端已轉 ready，但顯示時畫面沒更新（推測隱藏期間 WebKit 暫停計時器、DOM focus 事件不可靠）→ `show_settings` 送 `settings://shown`，設定頁收到、取得焦點、變為可見時都立即重查並重排輪詢，未 ready 持續每秒輪詢（`shouldKeepPolling`）。
  - 實測三（Kim 2026-12-16，`23f229f`）：按「重新啟動 Sumi」重開成功、log 權限 OK，設定頁仍顯示「要重新啟動 Sumi 才會生效」＋按鈕，再按也一樣，直到在其他 App 雙擊 ⌘C 才消失——pending 只看「有沒有收過按鍵」，分不出「授權後還沒重開」和「已重開、只是還沒按鍵」→ 啟動時記下 preflight（`GRANTED_AT_LAUNCH`），狀態改四種（`monitor::permission::status`，純函式有測試）：`denied`／`needs_restart`（執行中才授權、未收到按鍵 → 黃色提醒＋按鈕）／`waiting_first_key`（啟動時就有權限、未收到按鍵 → 綠色「已就緒，到其他 App 雙擊 ⌘C 試試。」，無按鈕）／`ready`（無提示）；輪詢到 ready。
- **狀態**：已修（Kim 四輪實測通過，最後一輪 `7202f73`，2026-12-16）

### 31. 雲端優先關 Wi-Fi 退回本機要 16–18 秒，Glance 常被 15 秒閒置先關掉
- **症狀**：驗收第 2 項（review-bridge 18.C）：關 Wi-Fi 後雙擊 ⌘C 約 660 字英文，18–19 秒才出「Apple AI」；閒置關閉 15 秒時幾乎看不到結果。填錯 key（第 3 項）也要 6–11 秒。Kim 體感升級 27.3 後 Apple AI 變慢。
- **根因**（2026-12-16 log＋程式已確認；②經 #32 分辨測試確認）：
  - ① Google 失敗本身花 10 秒（log 已確認）：Wi-Fi 剛關的前幾次都剛好 10.0 秒才報 network（如 sumi.log 3157→3158、3167→3168、3177→3178、3233→3234），之後的同類請求 2–300 ms 就失敗（3254、3265）。10 秒是整個請求的上限（`providers/mod.rs:274`），3 秒連線上限（`:268`）沒起作用。懷疑：請求沿用 Wi-Fi 還在時建立的 HTTP/2 連線，沒有「連線階段」可逾時，要等整體 10 秒；系統確認連線斷了之後才變成秒退。
  - ② 本機那段 6–8 秒：退回後走完整本機流程（`router.rs:1090`），裝置端模型與比對參照同時跑。參照本該用快速模式（0.1–1 秒），但 08:14:40 第一次本機呼叫時 en→繁中快速模式回 not_installed，被記成「不支援」（sumi.log 3095，`router.rs:497`），之後參照一律 highFidelity（5–10 秒），模型同時變慢（同一段 335 字：12-14 中位數 2.4 秒、n=5 → 12-16 7.4 秒、n=1）。同一個標記造成 #32。
  - ③ 閒置計時在翻譯中照樣跑（程式已確認）：`glance::show` 一開窗就 `touch_idle`（`windows/glance.rs:149`），只在收到結果、錯誤或滑鼠活動時重設（`:192`）；15 秒到就關窗，結果回來時 `pipeline.rs:247` 看到浮窗已關就丟掉。log 3233→3236、3315→3321 都是開窗後剛好 15.0 秒 `hide (idle)`，0.4–2.6 秒後結果才到。這是獨立的設計缺陷，本機優先翻長文也會遇到。
  - 27.3 變慢：沒有證據指向系統本身。升級時間 2026-12-15 16:05（`softwareupdate --history`）。同條件比較：Apple 翻譯 →英 400 字 中位數 4.47 秒（n=7）→ 4.33 秒（n=3）；裝置端模型 →英 300 字 5.28 秒（n=3）→ 5.39 秒（n=3）；兩者都沒變。只有「→繁中」變慢，時間點對得上 ② 的標記（1,100–2,000 字翻繁中：快速模式中位數約 0.59 秒、n=30 → highFidelity 約 7 秒、n=2）。樣本少，只能說「沒看到 27.3 本身變慢」。
- **修法**（Kim 2026-12-16 拍板三項全做，review-bridge 19）：
  - ③ `windows/glance.rs`：顯示「翻譯中」時閒置計時只設 60 秒安全上限（`LOADING_MAX_MS`），翻譯中滑鼠活動不重設；結果／錯誤送出後（`pipeline.rs` `set_loading(false)`）才照設定秒數倒數。判斷抽成 `idle_delay_ms`（有測試）。Esc、點外面不變。
  - ① 雲端優先 MT 整個請求上限 10 → 5 秒（`providers::mt_request_timeout`）；連線上限仍 3 秒；本機優先維持 5／10 秒。
  - ② 跟 #32 一起修：快速模式「不支援」標記 5 分鐘後過期。
  - 後續：雲端優先上限再降到 3 秒（#33）。
- **狀態**：已修（Kim 2026-12-16 實測：翻譯中不會被關、斷網英翻繁中變快、Workbench 預覽正常；review-bridge 20.B）

### 32. 本機優先時，Workbench 英翻繁中不再出「Apple 翻譯 · 預覽」
- **症狀**：驗收第 5 項：切回「本機優先」後，Workbench 打兩三個英文字，停頓 0.4 秒沒有「Apple 翻譯 · 預覽」，約 1.5 秒後直接出「Apple AI」。開著 Workbench 改設定、或改完重開 Workbench 都一樣。
- **根因**（已確認：Kim 2026-12-16 16:51 連網重開 Sumi，Workbench 英→繁中有預覽，log `preview: lowLatency ok` 21–272ms；27.3 快速模式本身正常）：
  - 08:14:40 關 Wi-Fi 測第 2 項時，比對參照的 en→繁中快速模式回 not_installed，`reference_translation` 把這個語言對記成「不支援快速模式」（sumi.log 3095，`router.rs:497`）。標記放在全 App 共用的記憶體集合裡（`providers/apple_translation.rs:64`），沒有期限，**只有重開 Sumi 才清掉**。重開 Workbench 不算重開 App。
  - 預覽遇到已標記的語言對直接回 `NoFastMode`（`router.rs:857`），也不寫 log，前端就只等 1.5 秒後的完整翻譯。08:36–08:37 的 Workbench 只有 Full、沒有任何 `preview:` 行，而且 17 字、29 字的參照也是 HighFidelity（sumi.log 3509、3511），證明標記還在。翻譯順序設定有生效：完整翻譯走 Apple AI，不是 Google。
  - 推測：快速模式在離線或剛升級 27.3 時回 not_installed（可能是快速模式資源要另外下載）。12-14 在 27.2.1 上 en→繁中快速模式成功數十次；12-16 這次是 27.3 上第一次呼叫，當時正好沒有網路。
  - 分辨方法（Kim 實測）：Wi-Fi 開著，重開 Sumi，本機優先，在 Workbench 打幾個英文字。如果出現預覽，log 會有 `preview: lowLatency ok`，就是「離線那次被記住」。如果連網時仍是 `preview: lowLatency failed: not_installed`，就是 27.3 的快速模式本身不能用，要到「系統設定 › 一般 › 語言與地區 › 翻譯語言」查看。
- **修法**（Kim 2026-12-16 拍板）：`LowLatencyUnsupported` 改記到期時間，所有錯誤（not_installed、unsupported…）一律 **5 分鐘後過期**（`LOW_LATENCY_UNSUPPORTED_TTL`；逾時照舊不記）。不分錯誤種類：真的不支援的語言對每 5 分鐘只多試一次（約 5 ms），換來不必判斷哪些錯誤是暫時的。預覽因標記跳過時寫 `preview skipped: lowLatency marked unsupported for en->zh-TW (expires in Ns)`；記下標記的 log 改為 `uses highFidelity for the next 300s`。過期判斷用可注入時間測試。
- **狀態**：已修（Kim 2026-12-16 實測：連網本機優先 Workbench 預覽每次約 0.04 秒，隨後換成 Apple AI。這次斷網沒觸發 not_installed，5 分鐘過期靠單元測試把關）

### 33. 雲端優先關 Wi-Fi，中翻英退回本機仍要 21 秒
- **症狀**：#31 修好後實測（Kim 2026-12-16，`aef6f6f`，macOS 27.3）：英翻繁中退回本機約 4–6 秒，但 300 字中翻英要 21.0 秒（sumi.log 3711–3716）。
- **根因**（21 秒拆解已確認；Apple AI 變慢的原因是懷疑：系統 AI 功能搶算力）：
  - 三段**依序**執行：① Google 等滿 5.0 秒才回 network（3711→3712，雲端優先上限 `providers/mod.rs:272`，同 #31①）。② Apple AI 逾時 10.5 秒（3714）：上限＝6 秒＋每字 15 ms＝300 字 10.5 秒（`router.rs:411`）。同時跑的比對參照（快速模式）已經成功，只是 Apple AI 失敗時不寫它的耗時。③ 再跑一次 Apple 翻譯完整模式 5.4 秒才顯示（3715，`router.rs:660`）。
  - 為什麼要等第 ③ 段：Apple AI 失敗或被換掉時，設計上顯示完整模式（`router.rs:660`）。手上的快速模式譯文只在完整模式也失敗時才用，因為 12-14 判定中翻英快速模式會造字錯譯（`router.rs:510`、`:733`）。這是設計，不是 zh→en 被標成不支援快速模式（這段期間沒有標記 log）。英翻繁中沒有這段，因為 Apple AI 成功了。
  - Apple AI 中→英歷史（只算約 300 字，n=9）：2.6／4.8／5.0／5.3／5.4／5.7／6.2／**10.0**／**≥10.5（逾時）** 秒，中位數 5.4 秒。最慢的兩筆都在 12-16 17:21–17:25（台灣時間），前一筆是本機優先、有網路（3614），所以**和 Wi-Fi 無關**。
  - 懷疑：系統自己的 Apple Intelligence 功能同時在用模型。系統 log 顯示，兩次慢的期間，同一個推論服務都在跑系統的 `proofreading_review`（3B）與 `open_ended_extract`（300M）。同日 16:26（台灣時間）兩次正常（4.8、5.4 秒）時沒有其他功能。Apple 翻譯完整模式在 27.3 也是同一個 3B 模型（`instruct_3b.machine_translation`），所以第 ③ 段也受影響（依 400 字 4.3–4.7 秒推估，300 字平常約 3.5 秒，這次 5.4 秒）。另外 Apple AI 逾時後 Swift 端不會取消生成（`AppleBridge.swift:281`），可能和第 ③ 段搶算力（未證實）。
  - 預熱和這次無關：雲端優先不預熱（`router.rs:386`）；本機優先只預熱我的語言 zh-TW（log 174 次全是 zh-TW），所以中→英一直沒預熱。但 16:26 沒預熱也只花 4.8–5.7 秒。
  - 附帶發現：`fm_max_chars` 註解說 300 字上限是「15 秒逾時 ÷ 2.5」（`router.rs:711`），但 300 字實際逾時是 10.5 秒，餘裕只有中位數的約 1.9 倍。
- **修法**（Kim 2026-12-16 拍板，review-bridge 20）：
  - 方案 B：只在雲端失敗退回本機時（`cloud_fallback_blocking`），中／日／韓 → 拉丁語系（`cjk_to_latin`）跳過 Apple AI，直接跑 Apple 翻譯完整模式（highFidelity，不用會造字的快速模式）。判斷抽成 `router::fallback_skips_fm`（有測試）；Apple 翻譯不能用（缺語言包）時照原流程讓 Apple AI（未經比對）兜底。跳過時寫 log `cloud-first fallback: zh->en skips apple-fm (cjk to latin); apple-translation highFidelity`。本機優先不變。代價：斷網中翻英來源是「Apple 翻譯」。
  - 雲端優先 Google 整體上限 5 → 3 秒（`mt_request_timeout`；連線上限維持 3 秒）。預估斷網中翻英 300 字約 6.5–8.5 秒。
  - 一起做（review-bridge 19 備註）：確定退回本機時，Glance 載入中就顯示「連不上 Google，改用本機翻譯中…」（`glance://loading-note`）。
  - 不選：A／D（中翻英快速模式會造字，D 還會讓譯文在眼前被換掉）、C（最壞仍 14.5–16.5 秒，約 2/9 正常翻譯會被腰斬）。暫不做：E（Google 慢就先跑本機）等試過 B 再決定；F（逾時取消 Swift 生成）選 B 後非必要。
- **狀態**：已修，待實機驗證

## 已知取捨與排查線索（非缺陷 · 對應 audit L2/L3）

> 這節記「已知、目前可接受、不打算改」的點，避免日後被當新 bug 重查。
> 與上方缺陷分開：這裡沒有「要修」的動作，只留線索。

### L2. 過濾層「寧可錯殺」的已知誤判樣本（符合 D3，不改程式）
- **位置**：`monitor/filter.rs:107-130`（`is_long_hex` / `is_password_like`）。
- **現象**：以下正常內容會被判為 `Secret` 而**靜默不翻**（浮窗顯示「已略過可能的機密內容」）：
  - 純 40 碼 SHA-1（如 git commit hash）→ 命中 `is_long_hex`（≥32 碼 hex）。
  - 含連字號的 UUID（如 `550e8400-e29b-41d4-a716-446655440000`）→ 同時含數字＋符號＋字母，命中 `is_password_like` 通用密碼樣式。
- **取捨**：這是 [D3](decisions.md)「機密寧可錯殺、其餘寧可放行」的**刻意取捨**，不是 bug。誤殺的代價是「該段不翻」，遠小於漏放真機密。
- **狀態**：Accepted（不改）。若日後有人回報「commit hash／UUID 不翻」，先對照本筆，別當新 bug 重查根因。

### L3. `change_count()` 在 event-tap 背景執行緒讀 NSPasteboard（低風險）
- **位置**：`monitor/pasteboard.rs:18-20`（讀 `changeCount`）＋ `monitor/mod.rs:128`（在 event-tap callback 執行緒呼叫）。
- **現象**：`changeCount()` 於 CGEventTap 的背景執行緒讀取 `NSPasteboard.generalPasteboard`。NSPasteboard **並非保證 thread-safe**；clipboard manager 慣例上會背景輪詢 `changeCount`，故目前評估低風險、可接受，未改。
- **狀態**：Accepted（不改）。**排查線索**：若日後出現詭異的 `changeCount` 行為（D8 的「有/無新複製」分流誤判、讀到舊值、偶發 crash），把「背景執行緒讀 NSPasteboard」列為第一個懷疑點，考慮改到主執行緒讀或加同步。

### 12. Glance 空白白框卡在最上層，Esc／點外面／閒置都關不掉
- **症狀**：2026-11-30 開蓋（09:16 完整喚醒，前晚闔蓋過夜）後，畫面出現 340 寬、白底圓角陰影但內容全空的方塊，置頂、不能拖、關不掉；再雙擊 ⌘C 翻一個字後消失。首次遇到。
- **懷疑**：空白＝內容已套 `.hiding`（opacity 0）但卡片仍在 → `hide()` 已把 `visible` 旗標設 false，延遲 130ms 的 `orderOut` 卻沒生效（疑似闔蓋睡眠／DarkWake 期間執行）。Esc、點外面、閒置計時都以旗標為準 → 全部跳過而卡住；新的 show 把旗標設回 true 才恢復。
- **根因**：未確認（當時 release 版 env_logger 只寫 stderr，無 log 可查）。
- **觀察手段**：release 版 log 改寫 `~/Library/Logs/Sumi/sumi.log`；show/hide/orderOut 皆記錄（含呼叫來源）。再發生時找 `STUCK` 字樣：`glance show: was STUCK` = 證實卡住狀態；`orderOut ... STILL visible` = orderOut 有跑但沒生效；若卡住前最後一筆是 `fading out` 而無 `orderOut` = 主執行緒那步根本沒跑。
- **修法**：暫不修，先觀察；候選修法：`hide()` 不依旗標一律 `orderOut`、關閉判斷改看實際可見性、喚醒時強制收掉、選單列加「隱藏浮窗」。
- **狀態**：Observing
