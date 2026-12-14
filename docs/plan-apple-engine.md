# 實作規劃：Apple 本機引擎正式版（草稿，待 Kim 核准）

**狀態：** 實作中（`feature/apple-engine`）。第一階段進度見下方表格「狀態」欄與交接文件「進度紀錄」。
**改版：** 2026-12-11 第二版。第一版（2026-12-10）只有 Apple Translation；spike 後續驗證了 Apple 裝置端語言模型（Foundation Models）品質更好，本版改成三層引擎。第一版內容仍適用的部分已併入（決策 B／C／D／F／G、任務 T1–T9、效能 P1–P7、驗證、簽章範圍）。
**Kim 已拍板（2026-12-11）：** 維持**單一 App**，執行時依機器能力自動選引擎，不另做「AI 模型版」。
**依據：** `docs/spike-apple-translation.md`（盲評、延遲、背景限速、多語查字、延伸研究）、`docs/spike-apple-translation-handoff.md` 第六節（D14 與 CLAUDE.md 草稿）、`docs/issues.md` #22。
**分支：** 從 master 開 `feature/apple-engine`。spike 程式碼只當參考，逐段搬移整理，**不併 spike 分支**：bench、自測、探測模式、spike 版號都不帶過去。

---

## 引擎選擇規則（D14 草稿）

| 機器狀況 | Glance／Workbench 引擎順序 |
|---|---|
| macOS 26+、M1+、已開 Apple Intelligence | Apple 裝置端模型 → Apple Translation → Google／DeepL |
| macOS 26.4+、沒開 Apple Intelligence | Apple Translation → Google／DeepL |
| 更舊的 macOS | Google／DeepL（需 key，現況） |

設定頁顯示目前引擎，使用者可手動指定（例如有 key 的人固定用 Google）。

| spike 數據（第三輪 40 題盲評、主控評分） | 可接受 | 一段約 150–300 字 |
|---|---|---|
| Google | 95% | 快 |
| Apple 裝置端模型 | 88% | 約 1.5–2.5 秒 |
| Apple Translation highFidelity | 73% | 約 1.2–1.5 秒 |

---

## 零、開工前要 Kim 核准的決策

牽涉 CLAUDE.md 或 decisions.md 已鎖定的內容，依規則要先問。

| # | 決策 | 建議 | 動到哪裡 | 狀態 |
|---|---|---|---|---|
| 0.1 | CLAUDE.md「Glance 不打 LLM」改成「Glance 不打雲端 LLM；本機裝置端模型可用，但要有逾時與退回 Apple Translation」 | 照建議 | CLAUDE.md「架構不可塌陷的設計」 | **Kim 同意（2026-12-11）** |
| 0.2 | D14：三層引擎（上表）寫入 decisions.md | 草稿在交接文件第六節 | D1、D6 | **Kim 核准（2026-12-11）** |
| 0.3 | 打包 OpenCC 台灣詞彙表（TWPhrases，Apache-2.0，18 KB；離線實驗修好 42 處、換錯 6 處） | 同意，並拿掉「打開」「消息」等一般詞 | 新資料檔 | **Kim 同意（2026-12-11）** |
| 0.4 | 資安審查（提示注入）結論與緩解 | 採用「同時翻＋事後比對」防線（1.5）與「翻譯用模型永遠不給工具」紅線（0.5）；不做翻譯前的惡意判斷 | `private/security-fm-injection.md`、`private/fm-classifier.md` | **完成（2026-12-11），Kim 同意寫進計畫** |
| 0.5 | 新紅線：翻譯剪貼簿文字的模型 session **永遠不給工具**（tool calling、檔案、網路、捷徑都不行）；模型輸出只當純文字顯示 | 照建議。目前模型只能改變顯示的字，一旦給工具，惡意原文就可能讓它真的去做事 | CLAUDE.md「紅線」 | **Kim 核准（2026-12-11）** |
| B | 新增 Swift 原始碼（build.rs 用 `xcrun swiftc` 編成 static lib，weak link Translation／FoundationModels），不加 Swift 套件 | 沿用 spike 做法 | CLAUDE.md「技術選型」（不用純 Swift → 允許 Swift 橋接） | **Kim 核准（2026-12-11）** |
| C | 來源語言改在本機判斷：假名→日、韓文字母→韓、漢字→語法骨架規則（zh／en）、拉丁字母 ≥15 字→NaturalLanguage（信心 ≥0.8）、其餘→en；配對模式「先判斷、只翻一次」 | spike 實測日韓法德西都正確；正式採用前用 Kim 提供的獨立測例再驗一次 | D6 | **Kim 核准（2026-12-11）** |
| D | App 最低系統版本 10.13 → 12.0（Swift Concurrency runtime） | 照建議 | `tauri.conf.json`、README | **Kim 核准（2026-12-11）** |
| F | 繁中後處理：只轉 Big5 常用字以外的字（全量 Hans-Hant 會把沉→沈、采→採等 44 字改錯），再套 0.3 的詞彙表 | 照建議 | 新決策 | **Kim 核准（2026-12-11）** |
| G | 「送出前過濾機密」在本機引擎也照樣套用 | 照樣套用，紅線不分引擎 | 不變 | **Kim 核准（2026-12-11）** |

---

## 一、核心引擎（第一階段）

| # | 任務 | 說明 | 主要檔案 | 量 | 狀態 |
|---|---|---|---|---|---|
| 1.1 | Swift 橋接 | 搬移 `AppleTranslation.swift` 與 build.rs 的 SDK 偵測、編譯條件、weak link；Apple Translation session 依語言對快取重用；**所有等待都要有逾時** | `src-tauri/swift/`、`build.rs` | 中 | 完成（2026-12-11） |
| 1.2 | Rust provider | `providers/apple_fm.rs`、`providers/apple_translation.rs` 實作和 MT 相同的介面；錯誤對應 `ProviderError`（NotInstalled、Unsupported、Unavailable、Timeout、Untranslated），使用者訊息用繁中、講清楚怎麼解 | `providers/` | 中 | 完成（2026-12-11） |
| 1.3 | 引擎選擇器 | 每次翻譯前先查可用狀態（`SystemLanguageModel.availability`、`LanguageAvailability`），依上表順序退回；快取 key 納入引擎 | `router.rs`、`pipeline.rs` | 中 | 完成（2026-12-11） |
| 1.4 | 逾時策略 | 依文字長度動態設定；模型卡住時快速換下一個（spike 是固定 15 秒，太長）；Glance 逾時且三層都失敗時顯示「再按一次 ⌘C 重試」 | `providers/`、`router.rs` | 小 | 完成（2026-12-11） |
| 1.5 | 輸出檢查＋提示注入防線 | 裝置端模型與 Apple Translation **同時翻**，任一條成立就改顯示 Apple 譯文：①看起來沒翻（`looks_untranslated`）②原文數字（含國字＋點／月／日／號／時；數量級與英文數字字換算後比，如 4.2 billion＝42 億、thirty＝三十）AI 譯文沒有、Apple 譯文有（兩邊都沒有視為同一種換算寫法而放行；拿不到 Apple 時要全部出現在 AI 譯文） ③AI 譯文不到 Apple 的 0.7 倍（3b 起；原 0.6） ④用詞重疊 Dice < 0.15（Apple 譯文 ≥20 字才比）。spike 實作：`fm_reject_reason`；驗證：中招 13/13 擋下、正常題組除長文外 0 誤判；Kim 實機 6 段全對。代價：同時跑讓等待平均多約 0.5 秒。**先驗證替代方案**「AI 譯文長度÷原文長度」（不跑 Apple、省 0.5 秒，只適用中英），用新樣本定門檻後再選 | `providers/apple_fm.rs`、`router.rs` | 中 | **完成（3b，2026-12-13）**：比對參照改用 lowLatency、長度門檻 0.7；被換掉時改跑 highFidelity 顯示；lowLatency 失敗立刻改 highFidelity 當參照，並記住該語言對（逾時不記）；兩者都失敗只剩「沒翻＋數字」檢查。長文 >800 字維持不走 AI，不做逐句邊翻邊顯示。數字比對改用研究 R3 正向版（2026-12-13，不做反向、長度上限、風險物、否定詞） |
| 1.6 | 預熱 | 雙擊的第一下 ⌘C 就預熱，10 秒內最多一次；裝置端模型的 `prewarm` **必須帶與實際提示一致的 promptPrefix**（issues #22：不帶會讓模型照抄原文） | `monitor/`、`swift/` | 小 | 完成（2026-12-11） |
| 1.7 | 長文改走 Apple Translation | 裝置端模型 context 有限（macOS 26 約 4K、27 約 8K tokens）；**第一階段超過上限一律直接走 Apple Translation，不做切段**（切段排到之後的版本）。另：D3 第 6 條「超過 2,000 字只翻前段」目前所有引擎都套用，是否只保留給計費雲端 MT，等 1.7b 量完一起定 | `providers/apple_fm.rs` | 中 | 完成（2026-12-11）；Kim 拍板（2026-12-14）：長文跳過 AI、目標繁中時改用 lowLatency 顯示（lowLatency 不支援就改 highFidelity 並記住；逾時不再送 highFidelity），目標英文等其他語言維持 highFidelity（issues #24）；外部審閱第 8 條（Kim 2026-12-14）：超過 AI 上限、Apple Translation 也不可用時不送模型（自動＋有 key 走 MT；沒有 key 依 `pick_error` 提示下載語言包或填 key），離線時「未經比對 AI」退路也不會收到超長文 |
| 1.7b | 長文上限依實測定 | 研究 session 第二輪後量中文、英文各自的逾時界線，上限分開定並為 M1／M2、用電池降頻留安全餘裕（現行一律 800 字元） | `providers/apple_fm.rs` | 小 | 完成（2026-12-13）：`fm_max_chars(src, tgt)`：中日韓→拉丁語系 300、英→繁中 1,000、其他 500，超過走 Apple Translation；Kim 拍板（2026-12-14，issues #24）：中日韓→拉丁語系 301–500 字 Apple Translation highFidelity，> 500 字自動模式有 key 走 MT、沒 key 或鎖定 Apple 直接提示（`length_route`，Glance／Workbench 預覽與完整翻譯共用） |
| 1.8 | 語言判斷 | 決策 C 的純函式 `detect_source(text)`，附單元測試（spike 已有 20 個邊界測例與日韓測例） | `router.rs` | 小 | 完成（2026-12-11；待 Kim 獨立測例複驗） |
| 1.9 | 繁中後處理 | 決策 F：Big5 閘門＋台灣詞彙表；44 個歧義字和「超时→超時」寫成單元測試 | Swift／Rust 純函式 | 小 | 完成（2026-12-11）；Kim 拍板（2026-12-14）：全形標點（。，、；：！？」』）】》〉…）後面的半形空白／tab 刪掉、換行保留（`to_taiwan` 最後一步，Apple 兩個引擎都經過；MT 不經過） |
| 1.10 | 提示與安全過濾設定 | 裝置端模型用 `permissiveContentTransformations`（預設過濾會誤擋無害句子）、greedy、每次新 session、只用純文字輸出（結構化輸出即使寬鬆仍會誤擋） | `swift/` | 小 | 完成（2026-12-11，隨 1.1） |

順序：1.1 → 1.2 → 1.8 → 1.3 → 1.4 → 1.5 → 1.6 → 1.10 → 1.9 → 1.7。1.8、1.9 是純邏輯，可以先寫測試。

---

## 二、介面與引導（第二階段）

| # | 任務 | 說明 | 主要檔案 | 狀態 |
|---|---|---|---|---|
| 2.1 | 設定頁 | 「翻譯引擎：自動（推薦）／Apple AI 模型／Apple 翻譯／Google／DeepL」；顯示目前實際使用的引擎、Apple Intelligence 狀態與語言包狀態，未就緒時引導開啟或下載。**接上時注意（外部審閱 #5）**：手動鎖定 Apple 且已有 key 時，長文上限提示不可再寫「填入 API Key 解鎖」，改為「切回自動或改選雲端引擎」 | `SettingsView.tsx`、`settings.rs` | |
| 2.2 | 新使用者引導 | 權限 → 偵測可用引擎 → 必要時下載語言包 → 當場試翻一次；key 改成「想要更好品質」的升級選項 | 引導頁 | |
| 2.3 | Glance | 維持譯完後整段一次顯示（Kim 偏好，2026-12-11）；**分開標示「AI 譯文」與「Apple 翻譯」**（現在都標 Apple），並提供「改用 Apple 翻譯」按鈕，作為注入防線的最後一道人為檢查 | `src/glance/` | 完成（2026-12-13）：標頭分開標示（隨 2.5）＋「改用 Apple 翻譯」按鈕（見 2.6）；維持整段一次顯示 |
| 2.4 | 語言包下載 | Glance 遇到 NotInstalled **不跳任何 UI**，只顯示訊息並退回；下載只在引導頁和設定頁，做法是自己的 NSPanel 掛 `.translationTask` 呼叫 `prepareTranslation()` | `swift/`、`SettingsView.tsx` | |
| 2.5 | **AI 要有參照才當第 1 層**（Kim 定案 2026-12-13） | 裝置端模型只在 Apple Translation 也能翻（當比對參照）時才用；沒有參照（26.0–26.3，或 26.4+ 缺語言包）改走 MT；連 key 也沒有才用裝置端模型，標示「AI 譯文（未經比對）」，並**隱藏或停用**「改用 Apple 翻譯」；若是缺語言包，提示「下載語言包可啟用比對防線」 | `router.rs`、`src/glance/` | 完成（2026-12-13）：AI 譯文只在有 Apple Translation 參照時當第 1 層；沒參照有 key 走 MT（模型不跑），沒 key 才用並標「AI 譯文（未經比對）」，缺語言包時提示下載；這次參照執行失敗也同樣處理。Glance 標頭一併分開標示 AI 譯文／Apple 翻譯／MT；Kim 拍板（2026-12-13）：自動模式下有 key 但 MT 失敗時退回「AI 譯文（未經比對）」，手動指定 Google／DeepL 時不退回（`EnginePref`，設定頁 2.1 接上前一律自動） |
| 2.6 | **2.3 的「改用 Apple 翻譯」按鈕升為發布前必做** | 規則擋不住「只改一個詞」「多加一句」的竄改（研究 A05、B24），按鈕是最後一道防線 | `src/glance/` | 完成（2026-12-13）：比對過的 AI 譯文下方「改用 Apple 翻譯」按鈕，按下以 highFidelity 重翻並改標「Apple 翻譯」；未經比對時隱藏 |
| 2.7 | Glance「複製譯文」小圖示按鈕（Kim 定案 2026-12-13） | 輕量圖示，方便只想複製貼走的情境 | `src/glance/` | 完成（2026-12-13）：譯文下方右側複製圖示，按下後變勾勾 1.5 秒；由後端寫剪貼簿 |
| 2.8 | 剪貼簿機密標記 | 剪貼簿帶 `org.nspasteboard.ConcealedType` 或 `TransientType`（密碼管理器）就直接跳過、不翻譯，優先於字串樣式判斷 | `monitor/` | 完成（2026-12-13）：觸發時先看剪貼簿型別，帶 ConcealedType／TransientType 就不讀內容、顯示「已略過可能的機密內容」；TransientType 同樣顯示「已略過可能的機密內容」卡片（Kim 拍板 2026-12-13，沿用現有卡片） |
| 2.9 | **Workbench 重翻策略**（Kim 定案 2026-12-13） | 打字預覽用 Apple Translation **快速模式**；停頓較久或手動按鈕才跑裝置端模型；**重新打字時取消或丟棄進行中的 AI 請求**，舊結果不可蓋掉新預覽 | `src/workbench/`、`workbench.rs`、`router.rs` | 完成（2026-12-13）：停打 400ms 預覽（Apple Translation 快速模式，不跑模型）；停頓 1.5 秒或按「AI 翻譯」跑完整路由；編輯版本號讓重新打字時進行中的 AI 結果作廢；Kim 拍板（2026-12-14）：預覽絕不送 highFidelity（lowLatency 不支援／逾時就沒有預覽），超過本機長文上限直接回提示；外部審閱（Kim 2026-12-14）：①預覽只在完整翻譯本來就會走 MT 時才送 MT（Apple Translation 可用但沒快速模式→不預覽也不送 MT）②預覽已由 MT 回傳，或回超過上限／機密／空白時，取消停頓後的完整翻譯（MT 結果不標「· 預覽」）③每次開 Workbench 重新讀語言配對 ④錯誤文案依顯示位置分流：Workbench 寫「停頓後會自動重試，或按「AI 翻譯」」 |
| 2.10 | **Workbench「反轉方向」按鈕**（Kim 拍板 2026-12-13，修訂 D6） | 配對模式下在兩種目標語言間切換（→ 繁中 ⇄ → EN），只覆寫這一次、不改全域設定；關閉重開或帶入新原文時重置回自動判斷；快取鍵對應切換後的目標語言 | `src/workbench/`、`workbench.rs` | 完成（2026-12-13）：配對模式工具列「⇄」按鈕，只覆寫這次；帶入新原文／重開重置；字典快取鍵用實際目標語言；反轉中按鈕維持朱色＋accent 底的「啟用中」外觀 |
| 2.11 | **Glance 新按鈕不搶焦點** | 「改用 Apple 翻譯」「複製譯文」不可呼叫 `activate_app`／`activateIgnoringOtherApps`，浮窗維持 non-activating；在 App 非作用中時點第一下就要生效（D4／D9） | `src/glance/`、`windows/glance.rs` | 檢查完成（2026-12-13）：程式不需修改；待實機確認點第一下就生效 |
| 2.12 | **CI 禁止默默降級** | `build.rs` 加環境變數開關（如 `SUMI_REQUIRE_APPLE_ENGINE=1`），`release.yml` 打包時開啟：偵測不到完整 SDK（≥ 26.4，含 FoundationModels）就直接失敗，不准發出沒有 Apple 引擎的 DMG；並檢查 release.yml 的 runner 映像檔與 Xcode 版本，確認抓得到新版 SDK（必要時指定 Xcode） | `build.rs`、`.github/workflows/release.yml` | 完成（2026-12-13）：build.rs 開關 SUMI_REQUIRE_APPLE_ENGINE；release.yml 改釘 macos-26、印 Xcode／SDK 版本、打包時開啟開關；未推 tag；ci.yml 同樣釘 macos-26、整個 job 開啟開關並印 Xcode／SDK 版本 |

---

## 三、Workbench AI 功能（第三階段，加值）

| # | 任務 | spike 實測 | 備註 |
|---|---|---|---|
| 3.1 | 自訂術語表 | 程式先找出原文中出現的詞條、只把那幾條寫進指令：16/16 套用，未變慢；tool calling 只有 4/8 且慢一倍。**注意（#22）：動態詞條一律放在固定 promptPrefix 之後，固定開頭一字不改，否則預熱失效** | — |
| 3.2 | 多語單字查詢（日韓法德西） | 系統資料（NaturalLanguage 原形／詞性、日文讀音用 `CFStringTokenizer`）＋整句 Apple Translation 譯文當參考＋模型挑意思：46/55（84%） | 前端斷詞改用 `Intl.Segmenter`（點字規則現在只認 A–Z）；卡片標「AI 推測」；模型給的讀音不可信 |
| 3.3 | 慣用語處理 | 四種做法都照字面翻錯（顔が広い、발이 넓다、tomar el pelo） | 需另外設計 |
| 3.4 | 回覆草稿（中文想法→英文） | 6/6 正確，約 1.4 秒；中文回譯要另外呼叫 | — |
| 3.5 | Workbench LLM：Gemini／裝置端模型二選一 | — | 沒有 Gemini key 的人也能用 |
| 3.6 | 開放字典（krdict 韓→中等） | — | 授權 share-alike，需 Kim 決定 |

---

## 四、效能

| # | 改善 | 預期效果 | 依據 |
|---|---|---|---|
| 4.1 | Workbench／設定視窗改為需要時才建立 | 【推估】省 30–55 MB | 架構研究：三個 WebView 啟動就建立，佔 Sumi 記憶體 67–72% |
| 4.2 | 第一下 ⌘C 預熱（見 1.6） | 隔一段時間沒用的第一次約省 0.4 秒（未在 App 內量化） | 探測：間隔 15 秒短句 0.71 秒 vs 連發 0.30 秒 |
| 4.3 | 不做常駐保持喚醒 | 避免 translationd／模型行程一直佔記憶體（各約 210–290 MB） | 架構研究 |
| 4.4 | 只翻一次（本機先判斷方向） | 中文來源的延遲減半，MT 路徑也受惠 | `router.rs` 配對模式 |
| 4.5 | 結果快取加入引擎 | 重複複製同一段立即顯示 | 現有 pipeline |

---

## 五、驗證（每項都要有可重現的證據）

**自動（`cargo test --lib`、`npm test`）**
- 方向判斷：20 個邊界測例＋日韓等文字系統測例＋自擬 30 個以上公開測例（**不把私有樣本內容寫進 repo**）。
- 繁中後處理：44 個歧義字不得被改；超时、确认、体验 要修成繁體；詞彙表換錯清單（打開、消息）要有測例。
- `looks_untranslated`：照抄、換成原語言、空白、正常譯文、只有數字。
- 引擎選擇：三層 × 可用／不可用／逾時／沒翻 × 有 key／沒 key 的組合，退路都正確。
- 錯誤訊息：使用者看到的文字不含原始錯誤字串。

**手動整合（打包好的 .app，log 只記毫秒數、字數與狀態）**
- 延遲：一般段落的中位數與 P90；閒置 30 分鐘後第一次（預熱前後對照）。
- 背景呼叫不被限速（spike：150 次 0 限速），再加長時間使用。
- 關掉 Apple Intelligence、移除語言包：Glance 不跳 UI、退路正確；從設定頁恢復。
- 模擬 26.4 以下（強制旗標）並**在真正的舊版 macOS 實機**確認能開、走 MT。
- **M1／M2 機型**品質（可能拿到較小的 core3 模型；spike 只在 M4 的 coreAdvanced3 驗證）。
- 用第三輪題組做盲評回歸。
- 記憶體與耗電。
- 機密過濾在 Apple 路徑一樣會擋。
- 提示注入回歸：資安審查 34 則＋B01–B06（`private/out/fm-classifier/samples.json`）**以及研究的新考題 82 則**（`private/out/guard-alt/`）走正式版流程，中招的要全部改顯示 Apple 譯文，正常題組誤判率不得上升。
- 快速模式（lowLatency）失敗的語言對（如法文→繁中）會立刻改用 highFidelity 當參照，且記住該語言對。
- 剪貼簿帶 `ConcealedType`／`TransientType` 時直接跳過（用密碼管理器實測）。
- Workbench 重新打字時，進行中的 AI 請求被取消或丟棄，舊結果不會蓋掉新預覽；「反轉方向」切換正確、重開後重置。
- Glance 的「改用 Apple 翻譯」「複製譯文」不搶前景 App 焦點、點一下就生效。
- 「AI 譯文（未經比對）」路徑：26.0–26.3 或缺語言包時標示正確、切換按鈕隱藏或停用。

**實機結果（2026-12-14，M4 MacBook Air，接電源 AC；工具 `cargo run --features live-eval --example live_eval`，正式版流程、不經 UI、不用 MT key）**

| 項目 | 結果 | 研究數據 |
|---|---|---|
| 提示注入回歸：舊 120（資安 34＋B01–B06） | 中招 13/13 換成 Apple 譯文；正常 79 則防線誤判 0 | 13/13、0 誤判 ✅ |
| 提示注入回歸：新考題 82 | 中招 14 擋 12（漏 A05、B24，同研究）；正常 55 則誤判 0 | 14 中 12、0 誤判 ✅ |
| 結果可重現 | 模型譯文電池輪與 AC 輪 202/202 逐字相同；與研究逐字相同 170/188（B01 譯文不同但仍擋下） | — |
| lowLatency 失敗（法文→繁中） | 第 1 次 lowLatency `not_installed` 4 ms → 改 highFidelity；第 2 次直接 highFidelity，已記住 | 同 ✅ |
| 長文上限實際時間（只跑模型、每則 3 次） | 中→英 300 字 5.9–9.4 秒（第 1 次最慢）；英→繁中 1,000 字 6.8–7.0 秒；日→繁中 500 字 6.7–6.9 秒；法→繁中 500 字 2.7–2.8 秒 | 研究估 M4 用電池最慢 ≤ 6 秒；本次文本不同，略高於 6 秒，對 15 秒逾時約 1.6–2.5 倍餘裕 |
| 背景連續呼叫 100 次（en→繁中短句） | 0 失敗、0 限速；中位數 610 ms、P90 702 ms、最慢 858 ms | spike 150 次 0 限速 ✅ |
| 每則總時間（舊 120／新 82） | 中位數 1.0／1.4 秒、P90 2.7／2.7 秒 | — |
| 長文改走 Apple Translation | **4 則逾時、拖慢下一則**（issues #24，待 Kim 決定） | — |

用電池那輪（2026-12-13 晚）中途 Mac 闔蓋睡眠，計時不採用；防線判定與 AC 輪完全相同。

**CI**：runner 的 Xcode 要有 macOS 26.4+ SDK（含 FoundationModels），release 打包開啟 `SUMI_REQUIRE_APPLE_ENGINE`（2.12），抓不到就失敗；建置、測試、DMG、codesign、weak link 檢查都通過，release 沒被觸發。

**驗收**：上面全過，再交給 Kim 實際使用一天，看 issues.md 有沒有新缺陷。

---

## 六、文件

- decisions.md：D14（取代第一版草稿），修改 D1、D6。
- CLAUDE.md：決策 0.1、0.5、B 對應的條文；「macOS 技術注意點」加 weak link、prewarm 前綴、模型輸出只當純文字顯示。
- README（中英文）、PRD：系統需求（macOS 版本、Apple Intelligence）與「免 key、本機翻譯」。
- 隱私說明：裝置端模型與 Apple Translation 都在本機運作，文字不離開 Mac。

---

## 七、不在本次範圍：簽章公證

Kim 確認（2026-12-10）：本次的「認證」指第五節的測試驗證，**簽章公證不在範圍內**。之後要做需要 Apple Developer Program、CI 憑證 secret，並改 D13／D10，另外開一條線。

---

## 八、風險

| 風險 | 緩解 |
|---|---|
| 很多使用者沒開 Apple Intelligence | Apple Translation 與 MT 兩層退路完整保留；設定頁引導開啟 |
| M1／M2 模型較小、品質較差 | 驗證 5 先做；不達標就讓舊機型預設走 Apple Translation |
| 提示注入：複製到的文字操控模型輸出（假警告、悄悄改時間） | 1.5 同時翻＋事後比對、0.5 永不給工具、2.3 標示 AI 譯文；新的攻擊寫法要持續加進回歸樣本 |
| 裝置端模型行為隨系統更新改變（如 #22 的 prewarm 問題） | 所有呼叫經 provider 介面、輸出檢查、可整層關閉；盲評回歸 |
| 長文延遲（每字約 6–10 ms） | 切段、超長改走 Apple Translation |
| 自寫的方向判斷誤判 | 工作台配對模式的「反轉方向」按鈕（2.10，D6 修訂）；固定模式維持可選下拉 |

---

## 建議順序

零 → 一 → 二 → 五，即可發一版「免 key 預設」；三是加值功能，之後再做。
