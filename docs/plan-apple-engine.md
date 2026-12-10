# 實作規劃：Apple 內建翻譯引擎正式版（草稿，待 Kim 核准）

**狀態：** 規劃，還沒開工。前提是 spike 最終結論為 Go 或有條件 Go。
**依據：** `docs/spike-apple-translation.md`（Q1–Q5、通過標準）、`spike/apple-translation/private/positioning.md` 和 `competitors.md`（同類工具做法）。
**範圍：** 讓 macOS 26.4 以上的使用者裝好就能翻，不需要任何 key。Google／DeepL 保留為品質升級選項。macOS 26.4 以下照舊走 MT＋key。

---

## 一、開工前要 Kim 核准的決策

這些都牽涉 CLAUDE.md 或 decisions.md 已鎖定的內容，依規則要先問。

| # | 決策 | 我的建議 | 動到哪裡 |
|---|---|---|---|
| A | 預設引擎：26.4 以上預設 Apple，以下維持 Google／DeepL | 照建議 | D1、CLAUDE.md「技術選型」第 14、16 行 |
| B | 新增 Swift 原始碼（build.rs 用 `xcrun swiftc` 編成 static lib，weak link Translation.framework），不加 Swift 套件 | 沿用 spike 做法 | CLAUDE.md「技術選型」（不用純 Swift → 允許 Swift 橋接） |
| C | 來源語言改在本機判斷，不再靠 MT 回傳的 `detected_source` | 「語法骨架」規則（20 段樣本和 20 個邊界測例都 0 錯；另外兩種規則在邊界測例錯 4–5 個，見 spike 報告 Q1）。正式採用前要再用 Kim 提供的獨立測例驗一次 | D6 |
| D | App 最低系統版本 10.13 → 12.0（Swift Concurrency runtime） | 照建議 | `tauri.conf.json`、README |
| E | Glance 用哪個模式（lowLatency／highFidelity） | **等盲評**：品質差不多就選 lowLatency | 新決策 |
| F | 繁中後處理：全量 Hans-Hant、只轉 Big5 常用字以外的字，或詞彙層級（OpenCC，屬於新依賴） | **只轉 Big5 常用字以外的字**：全量做法會把 44 個常用字改錯（沉→沈、采→採、干→乾），這個做法不會轉錯；代價是「后台」這類常用字裡的簡體字形修不到（見 spike 報告 Q4） | 新決策 |
| G | 「送出前過濾機密」在本機引擎也照樣套用 | 照樣套用，行為一致、紅線不分引擎 | 不變 |

---

## 二、任務拆分

從 master 開 `feature/apple-engine`。spike 程式碼只當參考，逐段搬移整理，**不併 spike 分支**：bench、自測、spike 版號都不帶過去。

| # | 任務 | 主要檔案 | 量 |
|---|---|---|---|
| T1 | **Swift 橋接**：搬移 `AppleTranslation.swift` 和 build.rs 的 SDK 偵測與編譯條件；session 依語言對快取重用；**所有等待都要有逾時** | `src-tauri/swift/`、`build.rs` | 中 |
| T2 | **Rust provider**：新增 `providers/apple.rs`，實作和 MT 相同的介面；把錯誤對應成 `ProviderError`（NotInstalled、Unsupported、Timeout），使用者訊息用繁中、講清楚「怎麼了、怎麼解」 | `providers/mod.rs`、`apple.rs` | 中 |
| T3 | **語言判斷**：新增純函式 `detect_direction(text)`，用「語法骨架」規則決定方向（`spike/apple-translation/dir_rules.py` 是參考實作）；router 的配對模式改成「先判斷、只翻一次」（順便解掉現在中文來源要呼叫兩次 API 的問題） | `router.rs` | 中 |
| T4 | **Router／pipeline**：Apple 可用時不需要 key；不可用時退回 MT（有 key）或給出明確訊息；快取 key 納入引擎 | `router.rs`、`pipeline.rs` | 中 |
| T5 | **繁中後處理**：逐字判斷，Big5 常用字（A440–C67E）保留原字，其他字才套 Hans-Hant；44 個歧義字和「超时→超時」都要寫成單元測試 | Swift 端純函式 | 小 |
| T6 | **語言包**：用 `LanguageAvailability` 偵測。Glance 遇到 NotInstalled **不跳任何 UI**，只顯示訊息並退回 MT；下載只在引導頁和設定頁進行，做法是開一個自己的 NSPanel 掛 `.translationTask`，呼叫 `prepareTranslation()`（Mimi 的做法，MIT） | `swift/`、`SettingsView.tsx` | 中 |
| T7 | **引擎選擇與引導**：設定頁加「翻譯引擎：Apple（免 key、本機）／Google／DeepL」；第一次啟動的引導改成：權限 → 偵測 Apple 是否可用 → 必要時下載語言包 → 當場試翻一次 | `SettingsView.tsx`、`settings.rs` | 中 |
| T8 | **文件**：decisions.md 新條目、CLAUDE.md 修改、README 中英文版（「26.4 以上免 key、本機翻譯」）、PRD | `docs/` | 小 |
| T9 | **CI**：確認 runner SDK ≥ 26.4、檢查 weak link、release 流程不變 | `.github/workflows/` | 小 |

順序：T1 → T2 → T3 → T4 → T5 → T6 → T7 → T8 → T9。T3、T5 是純邏輯，可以先寫測試。

---

## 三、效能改善

目標依通過標準：熱翻中位數 <800ms、閒置後第一次 <1.5s，而且不讓 translationd 常駐吃記憶體。

| # | 改善 | 預期效果 | 依據 |
|---|---|---|---|
| P1 | **session 依語言對快取重用**，不要每次都新建 | 省下建 session 的固定開銷 | spike 熱路徑和新 session 差距小，但 Glance 是 App 內長駐，值得重用 |
| P2 | **雙擊的第一下 ⌘C 就預熱**：偵測到第一下時，對快取的 session 丟一個空字串或固定短字（不讀剪貼簿），第二下到的時候模型已經醒了 | 把閒置後的冷啟動藏進雙擊間隔（約 300ms） | 閒置後第一次 high 1086ms，大部分是喚醒 |
| P3 | **不做常駐保持喚醒**（只在使用者動作時預熱） | 避免 translationd 一直維持約 270MB | 方案 C、RSS 數據 |
| P4 | **Glance 和 Workbench 分模式**：Glance 用 lowLatency，Workbench 停止輸入後的重翻用 highFidelity（要等盲評確認品質差距） | Glance 穩定 <200ms；Workbench 品質優先 | Q3：lowLatency 20/20 <800ms |
| P5 | **只翻一次**：本機先判斷方向，取代「先翻成繁中、發現是中文再翻英文」 | 中文來源的延遲減半（MT 路徑也一起受惠） | `router.rs:81-85` |
| P6 | **逾時與退路**：Glance 等 Apple 最多 2 秒，逾時且有 MT key 就改走 MT，沒有 key 就顯示「本機翻譯沒有回應，再按一次 ⌘C 重試」 | 不會卡住（SwiftyCrow 記錄過閒置後可能永遠不回） | 同類工具調查第 1 點 |
| P7 | **結果快取**沿用現有 `cache_key`，加入引擎與模式 | 重複複製同一段時立即顯示 | 現有 pipeline |

---

## 四、驗證（每項都要有可重現的證據）

**自動（`cargo test --lib`、`npm test`）**
- 方向判斷：20 段樣本的期望方向（只用段號和期望值當測資，**不把樣本內容寫進 repo**），另外自擬 30 個以上的公開測例：短詞、中夾英、英夾中、日文漢字、數字和符號。
- 繁中後處理：44 個常用歧義字不得被改；沉浸、風采、彷彿、挽回、干擾、范先生 要維持原樣；超时、确认、体验 要修成繁體。
- Router：Apple 可用／不可用／NotInstalled／Timeout × 有 key／沒有 key 的組合，退路都要正確。
- 錯誤訊息：使用者看到的文字不含原始錯誤字串。

**手動整合（打包好的 .app，log 只記毫秒數和狀態）**
- 熱翻：20 段的中位數和 P90，兩種模式各量一次。
- 閒置 30 分鐘後第一次（加上 P2 預熱前後對照）。
- 記憶體：依檢查點 0 定案的上限。
- 移除繁中語言包：Glance 不跳 UI、退路正確；從設定頁下載後恢復。
- 模擬 26.4 以下（強制旗標）：自動走 MT 路徑，設定頁說明清楚。
- 機密過濾在 Apple 路徑一樣會擋。

**CI**：建置、測試、DMG、codesign 驗證、weak link 檢查都通過，release 沒被觸發。

**驗收**：上面全過，再交給 Kim 實際使用一天，看 issues.md 有沒有新缺陷。

---

## 五、不在本次範圍：簽章公證

Kim 確認（2026-12-10）：本次的「認證」指的是第四節的測試驗證，**簽章公證不在範圍內**。

備忘：同類工具調查把簽章公證排在第二優先，它可以解決「第一次要手動放行」和「每次更新後輔助使用權限失效」。要做需要 Apple Developer Program（年費）、CI 要放憑證 secret，也要改 D13／D10。之後如果要做，另外開一條線。

---

## 六、風險

| 風險 | 緩解 |
|---|---|
| 盲評不到 15/20 | 結論改成有條件 Go 或 No-go，本規劃不開工 |
| 26.4 以上使用者比例不明 | MT 路徑完整保留；README 寫清楚系統需求 |
| Apple 調整 Translation API 或模型行為 | 所有呼叫都經 provider 介面，必要時可以整個關掉 |
| 自寫的方向判斷誤判 | 工作台保留手動切換方向（順便補上現在的缺口） |
