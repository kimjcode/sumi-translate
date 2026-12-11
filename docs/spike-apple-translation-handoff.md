# Spike 交接：Kim 明天（2026-12-11）的驗收清單

主控 session 整理。完整證據在 `docs/spike-apple-translation.md`，實作規劃在 `docs/plan-apple-engine.md`。
所有 commit 都在 `spike/apple-translation`，**不併 master**。

---

## 一、通過標準目前的判定（Kim 訂的四條，原文不改）

| # | 標準 | 判定 | 依據 |
|---|---|---|---|
| 1 | 盲評：較佳的 Apple 模式在 20 段裡「可接受」≥ 15 段 | **不通過**（2026-12-11，Kim 授權主控代評） | Google 17、Apple highFidelity 12、lowLatency 11（／20）；詳見報告 Q4 |
| 2 | Hans-Hant 後處理後，簡體字殘留是 0 | **通過**（附限制） | 28 份 Apple 繁中譯文的殘留都是 0；但原始輸出本來就沒有簡體字，所以這批樣本證明不了後處理修得對 |
| 3a | 熱翻延遲中位數 < 800ms | **通過**（兩種模式都過） | lowLatency 55ms、highFidelity 634ms（20 段，在檢查點 0 之前量） |
| 3b | App 閒置 30 分鐘後第一次 < 1.5 秒 | **看盲評勝出的模式**：lowLatency 通過、highFidelity 不通過（見第四節） | 檢查點 0 後重測（#9，各 n=2）：low 768／716ms、high 1894／1764ms |
| 4 | 閒置記憶體增加量（上限由 Kim 決定） | **主控暫定：通過**，待 Kim 確認門檻 | 暫定方案 C：Sumi footprint 增加 ≤ 20 MB；實測 +2.0 MB（RSS −6.5 MB，雜訊大於差值） |

---

## 二、Kim 要親自做的事（依序）

### 1. 確認第 4 條的記憶體門檻（約 2 分鐘）
主控暫定方案 C：Sumi 本身的 footprint 增加 ≤ 20 MB 是硬門檻；RSS 並列參考；translationd 另外列、不設門檻；正式版不准用常駐保持喚醒。
理由：RSS 在同一個狀態內就差 20–30 MB，拿來當門檻判不準。不論用哪個指標，這次都通過。

### 2. 檢查點 3：盲評（約 30–40 分鐘）
- 打開 `spike/apple-translation/private/out/blind-v2.md` 看譯文，在 `blind-table.md` 每段的 A／B／C 填「可」或「不可」，台灣用語問題寫在最後一欄。
- **不要打開** `blind-key.md`。
- 填完告訴主控，主控會解盲，並依樣本類型統計（短詞、log、Jira、email、技術文件、中翻英、中英混雜、慣用語）。

### 3. 檢查點 2：移除語言包（Q2，約 10 分鐘）
1. 系統設定 → 一般 → 語言與地區 → 翻譯語言 → 移除「中文（繁體）」。
2. 在 repo 執行：
   ```bash
   cd src-tauri && cargo run --release --example apple_translate_bench -- status
   ```
   預期看到 `en->zh-Hant: NotDownloaded`。
3. 接著執行：
   ```bash
   cd src-tauri && cargo run --release --example apple_translate_bench -- show ../spike/apple-translation/q2-smoke.txt
   ```
   這個檔案只有一句公開的英文測試句。預期回 `ERR NotInstalled`，而且**不會跳出任何系統視窗**。請留意畫面上有沒有跳出東西。
4. 重新下載：回到同一個頁面，把「中文（繁體）」加回來並下載，等它顯示下載完成。各版 macOS 的按鈕位置可能不同，主控沒能在這台機器上實際操作確認。再執行一次第 2 步，應該回到 `Installed`。

### 4. 方向判斷的獨立測例（選做，約 10 分鐘）
主控寫的「語法骨架」規則在自己寫的邊界測例上全對，但可能過度擬合。請從日常工作挑約 30 句（中夾英、英夾中、短詞都要有），每句標好「應該翻成英文」或「應該翻成中文」，貼給主控驗證。這些句子不會寫進 repo。

### 5. 核准實作決策 A–G
見 `docs/plan-apple-engine.md` 第一節。盲評結果出來之前，E（Glance 用哪個模式）沒辦法決定。

---

## 三、主控自行評估過、請 Kim 抽查的地方

| 項目 | 主控的判斷 | 怎麼抽查 |
|---|---|---|
| 接手時的進度核對 | 任務書寫「都還沒 commit」，但實際上已經推了 3 個 commit；Q3 是在檢查點 0 之前量的，報告已註明 | `git log spike/apple-translation` |
| 盲評表改格式 | 80 個程式碼區塊和舊表逐字相同、看不出來源、不進 git | `blind.md` 和 `blind-v2.md` 對照 |
| 記憶體基準 | 主控用原始 CSV 獨立重算過，和執行 session 的數字一致 | scratchpad `mem/samples.csv`（換機或重開機後可能被清掉） |
| Hans-Hant 誤轉 | Big5 常用字裡有 44 個會被改錯；建議改成「只轉常用字以外的字」 | `xcrun swift spike/apple-translation/hanshant_gated.swift` |
| 方向規則 | 三種規則在 20 段樣本都對，在邊界測例錯 5／4／0 個 | `python3 spike/apple-translation/dir_rules.py spike/apple-translation/private/samples.txt` |
| 文件修正已推上 master | Kim 先叫主控「併入並推送」（master `9ebf96b`），後來文件 session 又說「先不併」。若要撤回，可以推一個 revert | `git log origin/master -1` |

---

## 四、閒置重測結果

量測時間：2026-12-10 17:47–19:47，在檢查點 0 之後。在 Sumi.app 行程內量 #9（en→zh-Hant，240 字元），順序 low→high→low→high，每次前面閒置 30 分鐘，時間含 Hans-Hant。主控已用原始 log 逐筆核對，數字一致，log 不含樣本內容。

| 輪 | 模式 | 閒置後第一次 | 熱路徑 | translationd CPU（閒置前→後） |
|---|---|---|---|---|
| 1 | lowLatency | **768 ms** ✅ | 146 ms | +0.01 s |
| 1 | highFidelity | **1894 ms** ❌ | 1323 ms | +0.03 s |
| 2 | lowLatency | **716 ms** ✅ | 170 ms | +0.02 s |
| 2 | highFidelity | **1764 ms** ❌ | 1171 ms | +0.02 s |

4 次都成功，沒有逾時；translationd 全程同一個 PID（14394），沒有重啟。

**「被喚醒」旗標：主控判定不作廢。** 程式的規則是「PID 或 CPU 有任何變化就算被喚醒」，所以 4 輪都被標成 true。不作廢的理由有兩點：
1. 閒置期間 translationd 的 CPU 只增加 0.01–0.03 秒，而兩次閒置之間那段（含兩次 #9 翻譯）增加 0.18–0.50 秒，差了一個數量級。
2. 第 3 條量的是「App 閒置 30 分鐘」，系統背景活動本來就是真實使用情境的一部分。如果要量更冷的情境（例如 translationd 剛重啟），那是另一個題目，不在原定標準內。

限制：短詞翻譯的 CPU 成本沒量過，所以不能完全排除中途有別的程式呼叫翻譯。

**第 3b 條的判定（依檢查點 0 的約定，看盲評勝出的模式）：**
- 盲評由 lowLatency 勝出：**通過**（716–768ms）。
- 盲評由 highFidelity 勝出：**不通過**（1764–1894ms）。檢查點 0 之前的附帶數據 1519／973／1128ms 是不同條件下量的，不併入統計，但也顯示這個模式變異很大。
- 可能的「有條件 Go」：如果 lowLatency 的盲評也有 ≥15／20，Glance 就用 lowLatency；Workbench 不受 1.5 秒標準約束，可以用 highFidelity。這正是規劃裡的 P4／決策 E，要等盲評才能定。
- 「第一次 ⌘C 就先暖機」（P2）能不能把 highFidelity 拉回 1.5 秒內，**目前只是推估，沒有量過**，不能當成通過的依據。
- 樣本只有 #9 一段長段落、各 n=2。短詞預期會比較快（highFidelity 約 5ms／字元），但沒有實測。

---

## 五、decisions.md／CLAUDE.md 修改草稿（**盲評通過才適用**，等 Kim 核准，主控不會直接改）

### decisions.md 新條目草稿

```markdown
## D14 — 預設翻譯引擎：macOS 26.4 以上用 Apple 內建翻譯（免 key、本機），Google／DeepL 改為品質升級選項（2026-12-1x）

**決策：** 系統版本 ≥ 26.4 而且語言包已安裝時，Glance／Workbench 預設用 Apple Translation（`TranslationSession(installedSource:target:preferredStrategy:)`），不需要任何 key；Google／DeepL 保留為使用者自己填 key 的升級選項。26.4 以下，或 Apple 不可用時，照 D1 走 MT。
**為什麼：** 「先申請 API key」是試用流失最大的關卡。Apple 翻譯是官方 API、在裝置端翻譯、不用 key、App 不會變大，符合「敏感文字不離開 Mac」。
**證據：** `docs/spike-apple-translation.md`。通過標準 4/4：盲評 X/20、簡體殘留 0、熱翻 p50 Y ms／閒置後 Z ms、footprint +2.0 MB。
**取捨：** 需要 macOS 26.4 以上；App 最低版本提高到 12.0（Swift Concurrency）；要在本機判斷來源語言（修改 D6）；繁中後處理用「只轉 Big5 常用字以外的字」；語言包下載只在引導頁和設定頁進行，Glance 永遠不跳系統 UI。
**取代：** 部分取代 D1（預設引擎）與 D6（偵測交給 MT）。
```

### CLAUDE.md 修改草稿

- 「技術選型」第 14 行：
  `框架：Tauri（Rust 後端 + React 前端）。不要改用 Electron 或純 Swift。`
  → 改成 `框架：Tauri（Rust 後端 + React 前端）。不要改用 Electron 或純 Swift；Apple Translation 以 Swift 橋接（build.rs + xcrun swiftc，不加 Swift 套件）呼叫，見 D14。`
- 「技術選型」第 16 行：
  `預設翻譯：快翻走 MT（Google/DeepL）；深度理解/文法走 Gemini（預設 LLM provider）。`
  → 改成 `預設翻譯：macOS 26.4 以上快翻走 Apple Translation（本機、免 key，D14）；26.4 以下或不可用時走 MT（Google/DeepL）。深度理解走 Gemini。`
- 「架構」第 3 點：`服務抽象層：MT / LLM(Gemini) / Dictionary / Cache` → 加上 `/ Apple（本機 MT）`。
- 「架構不可塌陷的設計」第 3 點：`Glance 速度路徑用「MT + 串流」` → `Glance 速度路徑用「Apple（lowLatency）或 MT + 串流」；Apple 逾時 2 秒，有 key 就改走 MT`。
- 「macOS 技術注意點」新增：
  - `Apple Translation：不能在主執行緒同步等翻譯結果（會死鎖）；所有等待都要有逾時；來源語言要自己判斷。`
  - `Translation.framework 一律 weak link；依 SDK 版本加編譯條件。`

## 六、新方向草稿：單一 App、執行時依機器能力選引擎（2026-12-11）

**Kim 已拍板（2026-12-11）：** 維持單一 App，不另做「AI 模型版」；執行時依機器能力自動選引擎。

下列 decisions.md／CLAUDE.md 文字仍是**草稿**，取代上面第五節的 D14 草稿；其中「Glance 可用本機 LLM」那條規則 Kim 尚未核准，主控不會直接改。

### decisions.md 新條目草稿

```markdown
## D14 — 單一 App、執行時依機器能力選翻譯引擎（2026-12-1x）

**決策：** 不分版本、不拆 App。每次翻譯依機器能力依序嘗試，失敗就換下一個：
1. Apple 裝置端語言模型（Foundation Models；macOS 26+、M1+、使用者已開 Apple Intelligence）
2. Apple Translation（macOS 26.4+、語言包已安裝）
3. Google／DeepL（使用者自填 key）
Glance 與 Workbench 共用這個順序；設定頁顯示目前使用的引擎，可手動指定。
**為什麼：** 免 key 才能降低新使用者門檻；裝置端模型盲評 88%（Google 95%、Apple Translation 73%）；拆成兩個 App 會互搶雙擊 ⌘C 與輔助使用權限、維護成本加倍。
**證據：** `docs/spike-apple-translation.md`（盲評、延遲、背景 150 次 0 限速、issues #22 根因與修法）。
**取捨：** 裝置端模型一段話約 1.5–2.5 秒，比 Apple Translation 慢 0.5–1 秒；要 Apple Intelligence；M1／M2 品質未驗證；預熱必須帶 promptPrefix（#22）；模型輸出要經 `looks_untranslated` 檢查；提示注入風險見資安審查。
**取代：** 部分取代 D1（預設引擎）、D6（來源語言改本機判斷）。
```

### CLAUDE.md 修改草稿（待 Kim 核准）

- 「技術選型」預設翻譯 → `依機器能力依序：Apple 裝置端模型 → Apple Translation → MT（Google/DeepL，需 key），見 D14。深度理解走 Gemini 或裝置端模型。`
- 「架構不可塌陷的設計」`Glance 速度路徑用「MT + 串流」，不要為了 Glance 直接打 LLM` → `Glance 不打雲端 LLM；本機裝置端模型可用（免費、不送外部），但要有逾時與退回 Apple Translation 的路徑`。
- 「macOS 技術注意點」新增：`Foundation Models 一律 weak link；prewarm 必須帶與實際提示一致的 promptPrefix（issues #22）；模型輸出只當純文字顯示。`

### 正式採用前待辦

- M1／M2 機型品質驗證（較小的 core3 模型）。
- 在真正的舊版 macOS 實測 App 能開、會退回 MT。
- 模型卡住時別等 15 秒：每次先查可用狀態、依文字長度縮短逾時。
- 資安審查（提示注入）結論與緩解。
