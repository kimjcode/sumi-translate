# Spike 報告：Apple Translation 當免 key 預設引擎

**日期：** 2026-12-10
**分支：** `spike/apple-translation`（不併入 master，providers 正式程式沒動）
**版號：** `0.10.0-spike.1`（和正式版區隔，DMG 檔名也會帶這個版號）
**授權：** 只在這個 spike 暫時不受 CLAUDE.md「技術選型」第 14、16 行限制
**新增依賴：** 無。沒有新的 crate 或 Swift 套件。Swift 原始碼用系統內建的 `xcrun swiftc` 編譯，Rust 只用 `std` 和既有的 `core-foundation`。
**測試機：** macOS 27.2.1 (26B131)、Xcode 27.2（SDK 27.2）、Swift 6.4.2、rustc 1.96.0、Apple 晶片

## 驗證物

| 檔案 | 用途 |
|---|---|
| `src-tauri/swift/AppleTranslation.swift` | Swift 橋接，提供 C ABI 函式：翻譯（callback）、語言包狀態、策略切換、Hans-Hant 後處理 |
| `src-tauri/build.rs` | 用 `xcrun swiftc` 編成 static lib；**weak link** `Translation.framework`；依 SDK 版本加編譯條件 |
| `src-tauri/src/spike_apple.rs` | Rust FFI 封裝、spike 專用 Tauri command，以及 App 內自測（`SUMI_SPIKE_APPLE_SELFTEST=1`，量延遲、閒置、RSS；log 裡不含任何文字內容） |
| `src-tauri/examples/apple_translate_bench.rs` | 延遲量測和三欄盲評表產生器（`status` / `show` / `latency` / `blind`） |
| `spike/apple-translation/probe.swift` | 最早寫的純 Swift 探針（不經 Rust） |
| `.github/workflows/ci.yml`（只改在這個分支） | 這個分支 push 時也跑 CI，並多打 DMG、印出 toolchain、檢查 weak link |

---

## 結論先講

| 題 | 結論 | 一句話 |
|---|---|---|
| Q1 Rust 能不能在沒有 SwiftUI 視窗的情況下呼叫 | **可行（有條件）** | 最低需要 **macOS 26.0**。主執行緒必須在跑 run loop，而且呼叫前要自己判斷來源語言 |
| Q2 語言包還沒下載時 | **有條件** | 不會跳系統 UI，翻譯時丟 `notInstalled`。偵測做得到。要引導下載得靠有視窗的 SwiftUI，或帶使用者去系統設定。本機重現不了，實測待補 |
| Q3 Glance 延遲 <800ms | **有條件**（26.4 以上看策略；26.0–26.3 沒量） | 20 段正式樣本：lowLatency **20/20** 達標（p90 75ms）；highFidelity（也就是預設）**14/20**（p90 901ms），失敗的都是長句；閒置後第一次 highFidelity 連短句都超標 |
| Q4 品質盲評 | **不通過** | 可接受段數：Google **17**／20、Apple highFidelity **12**／20、Apple lowLatency **11**／20。標準是較佳的 Apple 模式 ≥15，差 3 段；邊界判定全部改判也到不了 15 |
| Q5 GitHub Actions 打包 DMG 和 codesign | **可行（已實測）** | [CI run 48491430954](https://github.com/kimjcode/sumi-translate/actions/runs/48491430954) 通過：DMG 產出、`codesign --verify --deep --strict` 通過、Translation 是 weak link |

---

## 通過標準

以下是 Kim 在任務第五節訂的四條標準。依原規則，**看數據之前先定，之後不得修改**，原文照錄：

- 盲評：Apple（較佳的那個模式）在 20 段裡被判定「可接受」的至少 15 段
- 經過 Hans-Hant 後處理後，簡體字殘留是 0
- 熱翻（剛用過）延遲中位數低於 800ms；App 閒置 30 分鐘後的第一次翻譯低於 1.5 秒
- 閒置時的記憶體（RSS）增加量：檢查點 0 時由 Kim 決定上限

### 檢查點 0 確認事項（2026-12-10 確認）

- 四條都只套用在盲評勝出的那個 Apple 模式。
- 結論只涵蓋 macOS 26.4 以上，26.0–26.3 標「未驗證」。
- 閒置 30 分鐘測試要重量。理由是現有數據只用固定短句，而且 lowLatency 是排在 highFidelity 後面量的，數字偏低。
- RSS 上限還沒定，要等 master 對 spike 的基準數據。
- Q3 的延遲和 RSS 數據都是**在檢查點 0 之前**量的。

### 第 4 條：暫定寫法

> 主控暫定（2026-12-10，Kim 授權主控先自行評估，待 Kim 確認）：採方案 C。Sumi 本身閒置 footprint 增加 ≤ 20 MB 為硬門檻；RSS 並列供參考；translationd 另列不設門檻；正式實作不得用常駐保持喚醒。
> 判定：footprint +2.0 MB（RSS −6.5 MB）→ 不論用哪個指標都通過。

數據見 Q3「記憶體基準：master 對 spike」。

---

## Q1：Tauri（Rust）能不能在沒有可見視窗的情況下呼叫 Translation framework？

### 結論：可行，最低 macOS 26.0

**證據 1（SDK 介面）**：`Translation.swiftmodule/arm64e-apple-macos.swiftinterface`（Xcode 27.2）

```swift
@available(iOS 18.0, macOS 15.0, ...) public class TranslationSession {
  @available(iOS 26.0, macOS 26.0, *)
  convenience public init(installedSource source: Locale.Language, target: Locale.Language?)
  @available(iOS 26.4, macOS 26.4, *)
  convenience public init(installedSource:target:preferredStrategy:)
}
```

macOS 15 已有 `TranslationSession` 類別，但**沒有公開的 init**，只能由 SwiftUI 的 `.translationTask` 交給你。可以自己建 session 的 init 是 macOS 26.0 才加的。

**證據 2（Apple 文件）**：[TranslationSession](https://developer.apple.com/documentation/translation/translationsession) 寫明，沒有 UI 的情境可以直接用 `init(installedSource:target:)` 建立 session。

**證據 3（實測，鏈路一路打通）**：

1. 純 Swift CLI，沒有 bundle、沒有視窗：成功
2. Rust example 經 FFI 呼叫：成功
3. **真正打包出來的 `Sumi.app`** 行程內自測：成功（數字見 Q3）

### 條件與坑（都是實測踩到的）

1. **主執行緒必須在跑 run loop。** Translation 有些回呼會排到 main queue。在 CLI 裡讓主執行緒阻塞等結果會**死鎖**：第一版 bench 卡住，被 timeout 砍掉（exit 143）。改成主執行緒跑 `CFRunLoop` 之後就正常了。Tauri App 的主執行緒本來就跑 NSApp 事件迴圈，所以 App 內沒問題。正式實作時**不能在主執行緒上同步等翻譯結果**。
2. **要自己判斷來源語言。** `installedSource` 不能是 nil。現在 router 用 MT 回傳的 `detected_source` 決定方向，改用 Apple 就得先判斷。實測系統的 `NLLanguageRecognizer` **對中英混雜和短詞不可靠**：

   | 輸入 | 不限語言 | 限定 en/zh |
   |---|---|---|
   | 這個 PR 修了 race condition | en | en |
   | Jira 上的 ticket 請 assign 給我 | de | en |
   | OK | pl | en |
   | 部署 | — | zh-Hans（0.76） |

   中文句子夾英文術語會被判成英文，依 router 規則就會「翻成中文」，方向反了。bench 暫時用「CJK 字元占非空白字元超過 20% 就當中文」的規則，並允許每段指定方向。正式採用時，**語言判斷要當成獨立的設計題**。

   **20 段正式樣本實測**（`NLLanguageRecognizer`，macOS 27.2.1；只輸出段號和判斷結果，不輸出內容）：

   | 段 | 預期 | 不限語言 | 限定 en / zh-Hans / zh-Hant | CJK 比例 → 規則判斷 |
   |---|---|---|---|---|
   | 1–3、5（英文短詞） | en | en（#5 信心只有 0.45） | en（1.00） | 0.00 → en ✅ |
   | 4（中文短詞） | zh | zh-Hant（1.00） | zh-Hant | 1.00 → zh ✅ |
   | 6–13、20 | en | en | en | 0.00 → en ✅ |
   | 14–17 | zh | zh-Hant | zh-Hant | 0.65–0.92 → zh ✅ |
   | **18（中文句夾英文術語）** | zh | **en（0.45）❌** | **en（1.00）❌** | 0.29 → zh ✅ |
   | 19（英文句夾中文詞） | en | en（1.00） | en | 0.11 → en ✅ |

   - NaturalLanguage 判錯 **1/20（#18）**，而且限定語言後信心是 1.00，**錯得很有把握**，不能靠信心門檻擋下來。
   - 這次 20 段裡的短詞都判對了；先前自擬的 `OK`→pl、`Jira 上的 ticket…`→de 不在樣本內，所以「短詞不可靠」這點在正式樣本上**沒有重現**，但短詞信心偏低（#5 只有 0.45）。
   - CJK 比例規則 20/20 正確，但 20% 這個門檻只用這 20 段驗證過，#18 是 0.29、#19 是 0.11，離門檻都不遠。

   **三種本機方向規則對跑（主控，2026-12-10；純文字規則，沒有呼叫翻譯）：**

   | 規則 | 20 段正式樣本 | 20 個自擬邊界測例 |
   |---|---|---|
   | CJK 字元比例 >20%（bench 現用） | 0 錯 | **5 錯** |
   | 漢字數 > 英文詞數（NextAI 的做法） | 0 錯 | **4 錯** |
   | 語法骨架：有漢字而且沒有英文功能詞（the、is、to、when、please…）→ 中文；兩者都有時，比較漢字數和英文詞數，識別字（snake_case、camelCase、URL、路徑、版本號）不算詞 | 0 錯 | **0 錯** |

   - 前兩種規則都錯在「中文句子夾長英文識別字」，例如 `把 ENABLE_EXPERIMENTAL_FEATURE_FLAG 關掉`、`kubectl rollout restart deployment/api-server 之後就好了`、`https://… 打不開`、`staging 的 healthcheck 又 timeout 了`。
   - **限制（要一起看）：** 邊界測例和第三種規則都是主控自己寫的，期望方向也是主控判斷，有**過度擬合**的風險。正式實作前，需要一組不是規則作者寫的測例（例如請 Kim 從日常工作挑 30 句）再驗一次。
   - 重現：`python3 spike/apple-translation/dir_rules.py spike/apple-translation/private/samples.txt`（只輸出段號和對錯，不輸出樣本內容）。NaturalLanguage 那張表：`xcrun swift spike/apple-translation/nl_detect.swift spike/apple-translation/private/samples.txt`。
3. **最低系統版本會被拉高。** 連進來的 Swift 程式碼依賴 `@rpath/libswift_Concurrency.dylib`（系統從 macOS 12 起才內建），所以 **App 實際最低版本變成 macOS 12**（現在 Info.plist 寫的是 10.13）。翻譯功能本身用 `#available(macOS 26)` 擋，Translation 是 weak link，舊系統上 App 照樣能開，只是沒有 Apple 引擎。正式採用時應把 `minimumSystemVersion` 明確設成 12.0 以上。
4. **隱私：** Apple 文件說明翻譯都在裝置上處理。Apple 可能收集 bundle ID 和語言對的使用統計，但**不含原文或譯文**。這點和 Sumi 的紅線相容。

---

## Q2：繁中⇄英文語言包還沒下載時會怎樣？

### 結論：有條件。不會跳 UI；偵測做得到；要引導就得有視窗

**證據（Apple 文件）：**

- [`init(installedSource:target:)`](https://developer.apple.com/documentation/translation/translationsession/init(installedsource:target:))：語言沒安裝時翻譯會丟錯誤。要徵求下載同意，必須改用 `.translationTask` 提供的 session。
- [`canRequestDownloads`](https://developer.apple.com/documentation/translation/translationsession/canrequestdownloads)：直接建立的 session 不能請求下載，翻譯時丟 [`notInstalled`](https://developer.apple.com/documentation/translation/translationerror/notinstalled)。
- [`prepareTranslation()`](https://developer.apple.com/documentation/translation/translationsession/preparetranslation())：已經裝好或下載中時，不提示直接返回。
- SDK：`LanguageAvailability.status(from:to:)` 回傳 `.installed` / `.supported`（有支援但還沒下載）/ `.unsupported`。macOS 15 起就有。

**實測（本機）：**

- `canRequestDownloads=false`、`isReady=true`，和文件一致。
- 錯誤對應已寫好：`notInstalled` → `AppleError::NotInstalled`；`.supported` → `PackStatus::NotDownloaded`。
- `en→xx` 正確回 `Unsupported`。

**限制：這台重現不了「沒下載」。** 從 en 出發，38 種支援語言全部是 `installed`（翻譯資產有 3.1 GB）。實測步驟：到「系統設定 → 一般 → 語言與地區 → 翻譯語言」移除「中文（繁體）」，再執行：

```bash
cd src-tauri && cargo run --release --example apple_translate_bench -- status
```

預期 `en->zh-Hant: NotDownloaded`，接著 `show` 會回 `ERR NotInstalled`。**待做（需要使用者操作）。**

**能怎麼引導（設計選項，還沒實作）：**

- (a) 偵測到 `NotDownloaded` 就改走 MT，或提示「需要下載語言」。
- (b) 在 Workbench（一般視窗）掛一個看不見的 SwiftUI `.translationTask`，呼叫 `prepareTranslation()`，由系統跳出下載確認。NSHostingView 嵌進 Tauri 視窗這件事還沒驗證。
- (c) 帶使用者到系統設定的翻譯語言頁（深層連結還沒驗證）。

---

## Q3：Glance 延遲（目標 <800ms）

> 本節除了「記憶體基準：master 對 spike」和「閒置 30 分鐘重測」兩段之外，延遲和 RSS 數據都是**在檢查點 0（2026-12-10）之前**量的。

### 26.4 是 SDK 門檻還是執行期門檻？兩者都是

`TranslationSession.Strategy`、`init(installedSource:target:preferredStrategy:)`、`LanguageAvailability.preferredStrategy` 在 SDK 都標成 `@available(macOS 26.4, *)`（見 Q1 證據 1）：

- **編譯期：** SDK < 26.4 根本沒有 `Strategy` 這個型別，程式碼編不過。現在用 build.rs 偵測 SDK 版本後才定義 `SUMI_SDK_STRATEGY`；沒定義時降級成「一律用系統預設」。SDK < 26.0 時連 `installedSource` 都沒有，再降級成「Apple 引擎不可用」。三種情況都在本機用 `SUMI_FORCE_SDK_VERSION=15.5 / 26.0 / 27.2` 模擬建置過，全部通過。
- **執行期：** 就算用新 SDK 編譯，執行在 macOS 26.0–26.3 時符號也不存在，要靠 `#available(macOS 26.4, *)` 擋，擋下時回到系統預設。

所以 Q3 要分兩種情況：

| 系統 | 可選策略 | 本 spike 量到的 |
|---|---|---|
| macOS 26.0–26.3 | 不能選，只有系統當時唯一的行為 | **沒量**。這台是 27.2，需要 26.0–26.3 的機器或 VM 才量得到。當時的單一模型比較接近哪一種策略，無法從文件推斷 |
| macOS 26.4 以上 | lowLatency / highFidelity；**預設 = highFidelity** | 本機實測：`LanguageAvailability().preferredStrategy` 和預設 session 的 `preferredStrategy` 都回 `highFidelity` |

### 26.4 以上的延遲：正式樣本（20 段）

樣本是使用者提供的 20 段：短詞 5 段、log 3 段、bug 報告和 email、技術文件、中翻英，以及中英混雜。樣本本身放在 `spike/apple-translation/private/`，不進 git。量測方式：bench，macOS 27.2.1，時間含 Hans-Hant 後處理。熱路徑是同一 session 連翻 3 次的中位數，新 session 是每段前先丟掉 session 再翻。

| 策略 | 熱路徑 p50 | p90 | max | <800ms | 新 session p50 / p90 / max |
|---|---|---|---|---|---|
| lowLatency | **55 ms** | 75 ms | 137 ms | **20/20** | 58 / 80 / 140 ms |
| highFidelity（預設） | 634 ms | 901 ms | 1158 ms | **14/20** | 635 / 926 / 1180 ms |

逐段（熱路徑 ms）：

| # | 類型 | 方向 | 字元數 | lowLatency | highFidelity |
|---|---|---|---|---|---|
| 1–5 | 短詞 | 混合 | 4–14 | 5–16 | 183–203 |
| 6 | log | en→zh | 145 | 79 | **877** ❌ |
| 7 | log | en→zh | 118 | 56 | **800** ❌ |
| 8 | log | en→zh | 97 | 55 | 492 |
| 9 | 重現步驟 | en→zh | 240 | 137 | **1158** ❌ |
| 10 | bug 回覆 | en→zh | 135 | 51 | 634 |
| 11 | email | en→zh | 214 | 74 | **966** ❌ |
| 12 | 技術文件 | en→zh | 171 | 63 | 689 |
| 13 | 技術文件 | en→zh | 142 | 56 | 655 |
| 14 | 中文 email | zh→en | 77 | 75 | **901** ❌ |
| 15–17 | 中文 | zh→en | 38–70 | 35–65 | 541–681 |
| 18 | 中英混雜 | zh→en | 68 | 30 | 455 |
| 19 | 中英混雜 | en→zh | 107 | 44 | 603 |
| 20 | email | en→zh | 185 | 62 | **821** ❌ |

- highFidelity 失敗的 6 段都是長句（英文約 118 字元以上，或中文 77 字）。短詞也要約 190ms，因為每次都有固定開銷。
- 方向全部依 CJK 比例規則判斷，沒有用 `@` 指定，20 段的結果都和預期一致（#18、#19 是中英混雜）。
- 實測順帶發現一個工具問題：盲評第一次執行時，bench 每段都讀一次 Keychain，導致系統一直跳密碼框。已改成每次執行只讀一次（`OnceLock`，成功或失敗都快取）。正式程式沒這個問題，因為它有 `SettingsState` 的快取。

### 26.4 以上的延遲：暫用樣本（早期）

> 以下是**自擬的暫用樣本**，正式結論以上面的 20 段為準。

**(1) 不同長度（bench，6 段：log、user story、email、技術文件、中文 bug 回報、中文 Jira 備註）**

| 策略 | 熱路徑 p50 | p90 | max | <800ms |
|---|---|---|---|---|
| 系統預設 | 749 ms | 974 ms | 974 ms | 4/6 |
| highFidelity | 755 ms | 976 ms | 976 ms | 4/6 |
| lowLatency | **58 ms** | 81 ms | 81 ms | **6/6** |

highFidelity 約 5 ms/字元，148 字元的 log 是 974ms。

**(2) 閒置 30 分鐘後（在真正的 Sumi.app 行程內，固定短句 `The build finished successfully in 42 seconds.`）**

| 階段 | highFidelity | lowLatency |
|---|---|---|
| App 啟動後第一次 | 773 ms | 203 ms |
| 熱路徑 | 406 ms | 190 ms |
| **閒置 30 分鐘後第一次** | **1086 ms** ❌ | **495 ms** ✅ |
| 閒置後第二次 | 448 ms | 187 ms |

量測方式：App 啟動後先各翻兩次，接著完全不呼叫 Apple 翻譯 30 分鐘（06:56:15→07:26:15 UTC），再依序翻 high、low。

- **注意順序造成的偏差：** lowLatency 的「閒置後第一次」是排在 high 後面量的，那時 translationd 已經被 high 喚醒。所以 495ms 只是低延遲模型自己重新載入的時間，**低估了「整個服務都冷掉時直接用 lowLatency」的延遲**。要量乾淨，得另跑一輪只用 lowLatency 的閒置測試。
- 閒置期間其他 App（例如 Safari 翻譯）是否用過 translationd 無法控制。這台的 translationd 在整個測試期間是同一個 PID（14394），沒有重啟過。

**Glance 的意涵：** 26.4 以上用 highFidelity，連短句在閒置後都超過 800ms；lowLatency 在暫用樣本下都達標。可行的緩解方式是在第一次 ⌘C 時預熱，或定期 keep-alive（後者代價是 translationd 一直佔著記憶體，見下）。這些都還沒實作。

### 記憶體（RSS）

| 階段 | Sumi App | translationd（系統翻譯服務） |
|---|---|---|
| 服務原本是冷的（第一輪，翻譯前） | 107,616 KB | 43,136 KB |
| 第一次 highFidelity 翻譯後 | 109,488 KB | 269,648 KB |
| 第二輪基準（服務還留著上一輪的狀態） | 111,936 KB | 145,168 KB |
| 第二輪 high + low 熱路徑後 | 113,760 KB | 216,016–281,600 KB |
| 閒置 30 分鐘後 | 72,592 KB | 110,000 KB |
| 閒置後再翻一輪 | 73,856 KB | 213,584 KB |

- **Sumi 本身只多約 2 MB**（111.9→113.8 MB）。翻譯在系統的 `translationd` 行程裡做。
- **translationd 冷→熱多約 230 MB**（43→270 MB），兩種模型輪流用時在 214–282 MB 之間擺盪，閒置後會釋放一部分。
- 閒置期間 Sumi 從 113.8 降到 72.6 MB，是 macOS 對閒置行程的記憶體壓縮，和翻譯無關。
- 第一輪（App 中途被關掉）只取了閒置前的數據，閒置部分以第二輪為準。
- 以上這張表是檢查點 0 **之前**量的（2026-12-10 14:53–15:26）。

### 記憶體基準：master 對 spike（檢查點 0 之後，2026-12-10 16:15–17:45）

**條件：**

- macOS 27.2.1 (26B131)，release 打包的 .app。
- master 在 scratchpad 用 git worktree 建置（`2e8b03e`，0.10.0）；spike 是 `a489288`（0.10.0-spike.1）。
- **兩版都沒有 Accessibility 授權**（ad-hoc 新二進位），monitor 只在等授權、event tap 沒啟動，設定視窗都開著。

**三種狀態：**

- (a) master，啟動後不做任何事
- (b) spike，啟動後不呼叫 Apple 翻譯
- (c) spike，啟動 5 秒後 highFidelity、lowLatency 各翻一次固定短句，之後閒置

**量法：** 每次啟動後等 300 秒，接著每 30 秒取樣一次，共 10 次；a→b→c 交錯跑 3 輪，所以每個狀態 n=30。同時記錄 `ps -o rss` 和 `footprint -f bytes` 的 `phys_footprint`。表中數字是「3 輪各自的中位數」再取中位數，括號是全部 30 個樣本的範圍。

**Sumi 本身（MB）：**

| 狀態 | RSS | footprint |
|---|---|---|
| (a) master | 95.1（77.8–103.5） | 28.3（27.4–31.3） |
| (b) spike，不翻譯 | 96.6（72.3–99.3） | 28.5（28.0–30.4） |
| (c) spike，翻譯後閒置 | 88.7（79.0–95.8） | 30.3（29.2–30.7） |
| **(b) − (a)** | +1.5 | **+0.2** |
| **(c) − (a)** | −6.5 | **+2.0** |

- **RSS 不適合當門檻：** 同一個狀態內就差 20–30 MB，(c) 甚至比 (a) 還低，雜訊比差值大。這是 macOS 記憶體壓縮造成的。
- **footprint 穩定：** 每個狀態的範圍都在 4 MB 以內。連進 Swift／Translation 的成本是 +0.2 MB，做過翻譯後是 +2.0 MB。
- 第 3 輪期間，主控跑過短時間的 Swift 腳本（NaturalLanguage 語言判斷和 Hans-Hant 掃描，約 17:00–17:30，不涉及翻譯，也沒有建置 App）。第 3 輪的 footprint 和前兩輪一致。

**translationd（全程同一個 PID 14394，沒有重啟）：**

| 狀態 | RSS | footprint |
|---|---|---|
| (c) | 153.7（110.6–191.1） | 53.4（41.6–53.4） |
| (a)(b) | 第 1 輪 RSS 約 12、footprint 224（被壓縮）；第 2、3 輪 RSS 約 110、footprint 約 53 | |

- **這次沒有乾淨的 translationd 冷基準。** translationd 會留著前一次 (c) 的狀態，所以 (a)(b) 量到的不是冷的。
- 冷→熱的增量只能引用檢查點 0 之前那筆：**RSS 43→270 MB**（2026-12-10 14:53，第一輪 App 自測，第一次 highFidelity 翻譯前後）。

**不符閒置重測規格的附帶數據（保留）：** 三次 (c) 啟動後的第一次 highFidelity，都是固定短句、距上一次 Apple 呼叫約 30 分鐘、排在 lowLatency 之前，分別是 **1519 / 973 / 1128 ms**，其中一次超過 1.5 秒。這顯示閒置後的延遲變異很大，n=1 或 n=2 的正式重測都不能單獨當結論。

### 閒置 30 分鐘重測（檢查點 0 之後，2026-12-10 17:47–19:47）

量測方式：在真正的 Sumi.app 行程內（版本 `0.10.0-spike.1`，`SUMI_SPIKE_APPLE_SELFTEST=idle`、`ROUNDS=2`）量，樣本是 #9（重現步驟，en→zh-Hant，240 字元）。順序是「閒置 30 分鐘 → lowLatency → 閒置 30 分鐘 → highFidelity」，跑兩輪。每次閒置後翻一次 #9（閒置後第一次），緊接著再翻一次當熱路徑對照。時間含 Hans-Hant 後處理，逾時上限 10 秒。log 只記段號、模式和毫秒數。**每種模式 n=2。**

| 輪 | 模式 | 閒置後第一次 | 熱路徑 | translationd PID | 閒置前→後 CPU | 判定「被喚醒」 |
|---|---|---|---|---|---|---|
| 1 | lowLatency | **768 ms** ✅ | 146 ms | 14394 | 0:16.32 → 0:16.33（+0.01 s） | 是（嚴格定義） |
| 1 | highFidelity | **1894 ms** ❌ | 1323 ms | 14394 | 0:16.80 → 0:16.83（+0.03 s） | 是（嚴格定義） |
| 2 | lowLatency | **716 ms** ✅ | 170 ms | 14394 | 0:17.01 → 0:17.03（+0.02 s） | 是（嚴格定義） |
| 2 | highFidelity | **1764 ms** ❌ | 1171 ms | 14394 | 0:17.53 → 0:17.55（+0.02 s） | 是（嚴格定義） |

4 次都成功，沒有逾時。translationd 全程是同一個 PID（14394），沒有重啟。

**「被喚醒」的判定要注意：** 程式的判定是「閒置前後 PID 或 CPU 時間有任何變化」。4 輪閒置期間 translationd 的 CPU 各增加 0.01–0.03 秒（`ps -o time` 的解析度是 0.01 秒），所以按這個定義 4 輪都算被喚醒。作為對照，兩次閒置之間那段（每段含兩次 #9 翻譯）translationd 的 CPU 分別增加 0.47、0.18、0.50 秒。閒置期間的增量比一次翻譯小一個數量級，比較像 translationd 自己的背景活動，不像有別的 App 送翻譯請求進來。不過短詞翻譯的 CPU 成本沒量過，所以**無法完全排除**。**主控判定：不作廢。** 增量和翻譯成本差了一個數量級，而且第 3 條量的是「App 閒置」，系統背景活動本來就屬於真實情境。如果將來要量更冷的情境（例如 translationd 剛重啟），要先改判定標準，例如先量一段完全不呼叫的 30 分鐘，當作背景增量基準。

**對第 3 條通過標準（熱翻中位數 <800ms；閒置 30 分鐘後第一次 <1.5 秒）的意涵，只限 #9 這種 240 字元的長段落：**

- lowLatency：閒置後第一次 768 / 716 ms，熱路徑 146 / 170 ms，**兩項都達標**。
- highFidelity（26.4 以上的系統預設）：閒置後第一次 1894 / 1764 ms，**超過 1.5 秒**。這次熱路徑 1323 / 1171 ms 也超過 800ms。不過熱翻中位數的標準應該看 20 段樣本的 p50（634 ms，見上方正式樣本），不是只看 #9 一段。
- 和檢查點 0 之前那次（固定短句、lowLatency 排在 high 後面、495 ms）相比，這次 lowLatency 前面也閒置了 30 分鐘，所以 716–768 ms 是比較乾淨的數字。

### 長文（2026-12-10 20:58–21:06，Kim 核准補量）

**為什麼補量：** 前面最長只測到 240 字元。Google 任何語系、任何長度都能翻，Apple 要當預設，就得知道長文行不行。

**樣本：** `spike/apple-translation/long-samples.txt`（公開內容，進 git）。英文是本 spike 自擬的技術文件，內容是虛構服務的 runbook，較長段包含較短段的部分段落。中文摘自本 repo 的 `docs/PRD.md`，去掉表格、程式碼區塊和粗體標記。**這次沒有用 private 樣本。**

**量法：** bench `long` 子命令，macOS 27.2.1。每段 × 兩種模式，各先暖機 1 次，再連翻 3 次取中位數。時間含 Hans-Hant 後處理，單次上限放寬到 60 秒。原始表格在 `private/out/long.md`，譯文也在同一個資料夾。

以下除了標「推估」的地方，都是**實測**。

**整段一次翻（熱路徑 p50，ms）**

| 標籤 | 原文字元 | lowLatency | highFidelity | 狀態 |
|---|---|---|---|---|
| en-500 | 573 | 180 | 2,117 | 全部 ok |
| en-1000 | 1,062 | 325 | 3,928 | 全部 ok |
| en-2000 | 2,117 | 635 | 7,360 | 全部 ok |
| en-4000 | 4,071 | 1,218 | 14,159 | 全部 ok |
| zh-300 | 284 | 235 | 3,296 | 全部 ok |
| zh-1000 | 968 | 713 | 9,145 | 全部 ok |
| zh-2000 | 2,029 | 1,418 | 19,870 | 全部 ok |

- **沒有逾時、沒有錯誤、沒有長度上限錯誤。** 兩種模式 × 7 段 × 4 次（含暖機）全部回 ok。3 次之間的差距都在 ±5% 以內。
- **延遲大致和長度成正比**（實測 7 點）：
  - lowLatency：en→zh 約 0.3 ms／字元，zh→en 約 0.7 ms／字。
  - highFidelity：en→zh 約 3.5 ms／字元，zh→en 約 9.8 ms／字。
  - 所以 highFidelity 在 500 字元以上就超過 2 秒，2000 字中文要 20 秒。
- **長度上限探測**（en-4000 重複 2、4 倍，各 1 次，實測）：

  | 原文字元 | lowLatency | highFidelity |
  |---|---|---|
  | 8,144 | 2,916 ms | 28,658 ms |
  | 16,290 | 4,888 ms | 56,320 ms |

  全部 ok，譯文對原文的比例都是 0.29，沒有截斷。highFidelity 在 1.6 萬字元時已經接近 60 秒上限。**推估：** 超過約 1.7 萬字元，highFidelity 會碰到 60 秒上限；真正的框架上限在哪、有沒有上限，**沒測到**。

**正確性（實測）**

- **截斷：** 沒看到。
  - en→zh 的譯文／原文字元比例，4 種長度都在 0.28–0.32；zh→en 在 2.33–3.23。比例沒有隨長度掉下來。
  - 切段逐翻的譯文總字元數，和整段一次翻**完全相同**（6 組都一樣，例如 highFidelity zh-2000 兩邊都是 4,879）。
- **段落：**
  - en→zh：段落數和換行數完全保留（2／3／6／12 段）。
  - zh→en：**每一行都保留**（非空行數 7／21／57，都和原文相同），但**原文的單一換行會變成空行**。列表項和小標題之間各多出一個空行，所以用「空行切段」數會從 3→7、13→21、18→57。兩種模式都這樣。
  - 這是 Apple 輸出的行為，不是 Hans-Hant 造成的（英文譯文不會被這個轉換改到）。顯示時如果要保持原文的列表樣子，要再處理換行。
  - **未驗證：** en→zh 原文如果有單一換行，會不會也被撐開？這次英文樣本只有空行分段，所以沒測到。
- **簡體殘留：** 繁中譯文共 12 份（4 種長度 × 2 模式，加上 2000、4000 的切段版 × 2 模式），套完 Hans-Hant 後，用 OpenCC `s2t` 檢查。OpenCC 想改的字只有 3 種，逐一看上下文後**都不是簡體殘留**：
  - 「描述了」→「描述瞭」：OpenCC 改錯，「了」才對。
  - 「集群」→「集羣」：異體字，台灣通用「群」。
  - 「儀表板」→「儀錶板」：OpenCC 改錯，台灣寫「儀表板」。

  **簡體殘留是 0。**

**切段對照（評估「邊翻邊顯示」，實測）：** 按空行切段，依序逐段翻，每種 3 次取中位數。

| 標籤 | 段數 | 模式 | 第一段出來 | 全部加總 | 整段一次翻 |
|---|---|---|---|---|---|
| en-2000 | 6 | lowLatency | 115 ms | 671 ms | 635 ms |
| en-4000 | 12 | lowLatency | 118 ms | 1,313 ms | 1,218 ms |
| zh-2000 | 18 | lowLatency | 32 ms | 1,579 ms | 1,418 ms |
| en-2000 | 6 | highFidelity | 1,229 ms | 7,428 ms | 7,360 ms |
| en-4000 | 12 | highFidelity | 1,229 ms | 14,310 ms | 14,159 ms |
| zh-2000 | 18 | highFidelity | 251 ms | 20,235 ms | 19,870 ms |

- 切段的總時間只比整段多 1–11%，但**第一段出來的時間縮短 5–80 倍**。
- 第一段的時間取決於第一段多長：zh-2000 第一段是小標題，所以特別快。
- 「邊翻邊顯示」在兩種模式都可行：lowLatency 第一段約 0.1 秒；highFidelity 英文第一段約 1.2 秒，仍然超過 Glance 的 800ms。
- **推估：** 如果改成並行送出各段，總時間可能更短；但 translationd 能不能並行處理，**沒測**。
- **未驗證：** `TranslationSession` 有批次介面（`translations(from:)`），可以逐筆回傳結果。這次是用逐段呼叫模擬，沒有測那個介面。

**意涵（推估，給主控整合用）：**

- lowLatency 處理長文沒有問題：4000 字元約 1.2 秒，1.6 萬字元約 4.9 秒，也不會截斷。
- highFidelity 不適合直接翻長文，因為 2000 字以上要 7–20 秒。如果預設用 highFidelity，長文至少要切段、邊翻邊顯示，或是超過某個長度就改用 lowLatency。門檻要設在多少，請主控決定。

量測指令（長文）：

```bash
cd src-tauri && cargo run --release --example apple_translate_bench -- long ../spike/apple-translation/long-samples.txt ../spike/apple-translation/private/out
```

正式量測指令（樣本放 `spike/apple-translation/private/samples.txt`，這個資料夾在 `.gitignore` 裡）：

```bash
cd src-tauri && cargo run --release --example apple_translate_bench -- latency ../spike/apple-translation/private/samples.txt ../spike/apple-translation/private/out
```

---

## Q4：品質盲評

### 結論：不通過（2026-12-11 解盲）

**評分者與流程：** Kim 授權主控代評（Kim：「翻譯品質要由你判斷」）。評分標準先寫進 `blind-table.md` 才開始評；評分時沒有打開 `blind-key.md`，評分表存檔（09:47:18）後才解盲。Kim 自己抽看的兩格（11-B、12-B）都判「怪」，和主控的判定一致；解盲後這兩格分別是 Apple lowLatency 和 Apple highFidelity。

**評分標準：**
- 可：意思正確完整、關鍵詞沒譯錯，英文不好的讀者照著理解或照著做不會被誤導；語句小幅生硬可以接受。
- 不可：關鍵詞譯錯而改變意思、出現亂碼／錯字／造字、改壞程式碼字面、沒有翻譯、把原文要討論的字詞一起改掉。
- 台灣用語問題只記錄，不單獨造成「不可」。

**結果（可接受段數）：**

| 類型（段） | Google | Apple highFidelity | Apple lowLatency |
|---|---|---|---|
| 短詞（1–5） | 3／5 | 2／5 | 2／5 |
| log（6–8） | 3／3 | 2／3 | 2／3 |
| 重現步驟／bug 回覆（9–10） | 2／2 | 1／2 | 1／2 |
| email（11、20） | 2／2 | 2／2 | 1／2 |
| 技術文件（12–13） | 2／2 | 1／2 | 2／2 |
| 中翻英（14–17） | 4／4 | 3／4 | 2／4 |
| 中英混雜（18–19） | 1／2 | 1／2 | 1／2 |
| **合計** | **17／20** | **12／20** | **11／20** |

**穩健性：** 主控標成邊界（勉強給「可」）的 7 格裡，highFidelity 有 2 格、lowLatency 有 4 格。把這些改判也不會讓 Apple 變多；反過來，就算把 highFidelity 最可能放寬的 2 格「不可」（短詞的狀態詞、log 的校驗術語）改成「可」，也只有 14／20，仍未達 15。

**Apple 的錯誤型態（可驗證，對照 `private/out/blind-v2.md` 與 `blind-key.md`）：**
- **術語錯譯，改變意思**：短詞與技術詞最明顯，例如把 timeout 譯成「暫停」（三欄都錯）、把 idempotent 譯成意思相反的詞、把 regression test 直譯成 return test、checksum 譯成無意義的詞。
- **語境誤判**：把 reproduce 譯成「複製」、把 open items 譯成「未結專案」、把 recovery 譯成 response。
- **中翻英出現造字**（lowLatency 一段）。
- **大陸用語**：兩種 Apple 模式都會輸出「超時、固件、設備、構建、響應、主線程、發貨、校驗和、回滾」等詞。Hans-Hant 只轉字形、不轉詞彙，所以後處理救不回來；Google 這類詞明顯較少。
- 第 19 段（中英混雜、討論用語本身）三欄都不可：兩種 Apple 模式把要討論的大陸用語也換成台灣用語，句意被改掉；Google 則整句沒翻。

**限制：** 只有一位評分者，而且是 LLM（主控）；20 段樣本偏工作情境（車用儀表、韌體、bug 往來）。不過差距（Google 17 對 Apple 12）大於邊界格數，結論方向不受影響。

### 補充：日常文章盲評（第二輪，2026-12-11，Kim 要求）

**這一輪不改變第 1 條的判定。** 通過標準是看數據前定的，而且量的是工作樣本。這輪只回答另一個問題：不含專業術語的日常文字，Apple 夠不夠用。

**做法：**
- 主控自擬 20 題，放在 `spike/apple-translation/daily-samples.txt`，是公開內容，可以進 git。題型有日常對話、新聞片段、食譜、評論、慣用語，15 題英翻中、5 題中翻英。
- 因為主控看過第一輪的對照表，而 bench 的欄位排列原本是固定的，所以給 bench 加了 `SUMI_BLIND_SEED`，用 `/dev/urandom` 產生種子重新洗牌，種子沒有記錄。
- 評分標準先寫進 `private/out/daily/blind-table.md`，評完存檔（10:02:57）才解盲。標準沿用第一輪，另外補兩條：
  - 慣用語被逐字直譯、看不出原意的，算不可。
  - 語氣或人稱錯到改變意思的，算不可。

**結果（可接受段數）：**

| 方向 | Google | Apple highFidelity | Apple lowLatency |
|---|---|---|---|
| 英翻中（15） | 14 | 13 | 11 |
| 中翻英（5） | 5 | 5 | 4 |
| **合計** | **19／20** | **17／20** | **15／20** |

**怎麼讀這個結果：**
- **日常文字差距小**：highFidelity 只比 Google 少 2 段，兩種 Apple 模式都達到 15。
- **lowLatency 的結果不穩**：它有 5 格是邊界判定，全部改判的話最低只剩 10 段，可能的範圍是 10–15。highFidelity 的範圍是 14–18。
- **三個引擎都錯**的一題：「那天的票」被譯成「那天購買的票」。
- **Apple 獨有的錯誤**：
  - 慣用語直譯：break a leg 被兩種模式都譯成「打斷一條腿」或「腳趾頭別受傷」。
  - 只有 lowLatency 出現的：把 grab milk 譯成「喝牛奶」、漏掉「停班」、句子不通。

**兩輪合計（40 段）：** Google 36、highFidelity 29、lowLatency 26。主要的品質落差來自專業術語：工作樣本 Google 17 比 highFidelity 12，日常樣本 19 比 17。

**限制：** 題目和評分都出自主控，可能偏向主控自己覺得容易判斷的句型；只有一位評分者。

### 補充：第三輪（zh-TW 代碼 × 術語組／日常組，2026-12-11，Kim 要求）

**目的：** 看把 Apple 的中文代碼從 `zh-Hant` 改成 `zh-TW`，能不能減少大陸用語、提高品質（這個想法來自 Mimi 的做法，原本是推測）。

**做法：**
- 題目由另一個 session（round3-questions）撰寫，主控沒參與出題。術語組 `spike/apple-translation/round3-tech.txt` 和日常組 `round3-daily.txt` 各 20 題，各是 15 題英翻中、5 題中翻英，是公開的自擬內容。
- bench 新增 `blind5` 子命令，每題五欄：Apple 兩種模式 × `zh-Hant`／`zh-TW`，加上 Google。用 Fisher–Yates 加隨機種子洗牌。
- 評分標準先存在 `private/out/round3-rubric.md`。新增副指標「陸」：英翻中的譯文只要出現大陸用語就標記。
- 兩組評分表分別在 10:12:21、10:12:53 存檔，之後才解盲。

**結果一：`zh-TW` 沒有任何效果。** 兩種模式、40 題，`zh-TW` 和 `zh-Hant` 的譯文**逐字完全相同**（40／40），可以用 `private/out/round3-*/blind.md` 加上對照表核對。Apple 看起來是把兩個代碼對到同一個模型。這條路可以排除。另外，評分者在盲評時對這些相同譯文給的分數也全部一致，這可以當作評分一致性的檢查。

**結果二：品質（可接受段數）**

| 組別 | Google | Apple highFidelity | Apple lowLatency |
|---|---|---|---|
| 術語組 | **18**／20 | **15**／20 | 11／20 |
| 日常組 | **20**／20 | 14／20 | **17**／20 |

- 術語組的「陸」（1–15 題英翻中，出現大陸用語的格數）：Google 7、highFidelity 8、lowLatency 5。**這修正了第一輪「Google 這類詞明顯較少」的印象**：大陸用語三家都有，差距不大。
- 日常組 highFidelity（14）反而低於 lowLatency（17），和第二輪相反（17 對 15）。可見單輪 20 題、單一評分者的變異大約有 ±3 段，兩種 Apple 模式之間的差距在雜訊範圍內。

**四輪合計（80 段，主控評分）：**

| 輪 | Google | highFidelity | lowLatency |
|---|---|---|---|
| 第一輪 工作樣本 | 17 | 12 | 11 |
| 第二輪 日常（主控出題） | 19 | 17 | 15 |
| 第三輪 術語（他人出題） | 18 | 15 | 11 |
| 第三輪 日常（他人出題） | 20 | 14 | 17 |
| **合計** | **74／80（93%）** | **58／80（73%）** | **54／80（68%）** |

第 1 條的門檻（15／20）換算是 75%。highFidelity 的四輪合計是 73%，接近但沒達到；Google 是 93%。

**順帶發現：Hans-Hant 後處理會改錯字。** 日常組第 6 題 Apple highFidelity 的「自行車手表示」被轉成「自行車手錶示」。主控已實測：把本來就正確的繁體句子送進 ICU `Hans-Hant`，也會得到「手錶示」。「表」是 Big5 常用字，所以決策 F 的「只轉常用字以外的字」可以避免這個錯誤。這是決策 F 的又一個實例。


20 段的三欄盲評表已產出，放在 `spike/apple-translation/private/out/blind.md`，不進 git。三欄都沒有翻譯失敗。解盲對照在 `blind-key.md`，評完再打開。

工具：`apple_translate_bench blind <samples> <out>` 會產出

- `blind.md`：每段的原文和 A/B/C 三份譯文，順序由固定種子排列，**不標來源**
- `blind-key.md`：解盲對照，另外記錄每段的翻譯方向，以及 **Hans-Hant 後處理有沒有改動**那段 Apple 譯文

三欄分別是 Apple 低延遲（lowLatency）、Apple 高品質（highFidelity）、Google（走既有 `providers::translate`，key 從 Keychain 讀）。

**後處理：** 兩個 Apple 欄一律套 `applyingTransform(StringTransform("Hans-Hant"), reverse: false)`。

**風險（實測）：** Hans-Hant 是 ICU 的**字元層級**轉換，會把本來就正確的繁體字轉錯：

| 輸入 | 輸出 |
|---|---|
| 健康檢查在30秒後超时。 | 健康檢查在30秒後超**時**。✅ |
| 干擾訊號、乾淨、皇后、頭髮、發現、範圍、著作、只有 | **乾**擾訊號、…（其餘不變）❌ |
| 这个后台系统的发布 | 這個後台系統的發**佈** |

所以盲評時，key 檔標了「Hans-Hant 有改動」的段落，請特別留意是修正還是改錯。

**20 段正式樣本實測（翻成繁中的 14 段 × 兩種 Apple 模式 = 28 份譯文）：**

| 檢查 | lowLatency | highFidelity | Google（對照） |
|---|---|---|---|
| Hans-Hant 改動的段數 | 0/14 | 0/14 | 不套用 |
| 後處理後，OpenCC `s2t` 認為要改的字 | 0 / 382 字 | 1 / 398 字（「群」） | 1 / 389 字（「台」） |

- 「群」→「羣」、「台」→「臺」是 OpenCC 標準繁體偏好的**異體字**，台灣通用寫法就是「群」、「台」，**不算簡體殘留**。所以兩種 Apple 模式的**簡體殘留都是 0**。
- 這 28 份 Apple 原始輸出本來就沒有簡體字，Hans-Hant 一個字都沒改，所以這批樣本**也沒有轉錯字**。上面「干→乾」的風險是用自擬字串測出來的，這 20 段沒遇到。
- 限制：先前自擬樣本出現過「超时」，表示簡體殘留確實會發生，只是這 20 段沒觸發。單看這批樣本，**還不能說明 Hans-Hant 修得對**，只能說明它沒造成傷害。
- 檢查方式：用 OpenCC 檢查 `blind.md` 裡的 Apple 欄，以 `blind-key.md` 對應欄位。OpenCC 是字典建置原本就要的 Python 工具，不是新的 App 依賴。正式採用時，可以考慮換成詞彙層級的轉換（例如專案已經在字典建置用的 OpenCC），那會是新依賴的決策。

**全字表掃描：Hans-Hant 會改錯哪些正確的繁體字（主控，2026-12-10）**

方法：把 Big5（cp950）能編碼的 13,068 個 CJK 字逐字丟進 Hans-Hant（Foundation，macOS 27.2.1），列出被改掉的字。重現：`spike/apple-translation/hanshant_scan.swift`（輸入字表由 Python 以 cp950 產生，方法見檔頭）、`hanshant_gated.swift`（對照兩種做法）。Big5 字可以視為台灣繁中的合法用字。

| Big5 分級 | 被改動 | 性質 |
|---|---|---|
| 常用字（A440–C67E） | **44 字** | 大多是一簡對多繁的歧義字。改了會**把正確的繁體改錯** |
| 次常用字 | 63 字 | 大多其實是簡體字形（体→體、机→機、网→網、确→確、适→適），改了**多半是對的** |

常用字的 44 字：丑 丰 么 于 云 仆 佣 儿 几 占 后 听 喂 坏 夸 尸 帘 干 并 彷 征 愿 扑 挂 挽 斗 晒 朴 杆 杠 杰 沉 泄 涌 漓 筑 腌 舍 苧 范 荐 虫 虱 采。

實際句子（ICU 在部分詞會看上下文，例如「宿舍」「征服」「茶几」「皇后」沒被改）：

| 原文（正確繁中） | 全量 Hans-Hant |
|---|---|
| 沉浸式、風采、彷彿、挽回、干擾、范先生 | **沈**浸式、風**採**、**徬**彿、**輓**回、**乾**擾、**範**先生 |

替代做法「**只轉 Big5 常用字以外的字**」（不加依賴，用 Foundation 的 Big5 編碼判斷）：

- 上面那句全部保持原樣，**不會轉錯**。
- 「超时」→「超時」、「确认」→「確認」照樣修好（时、确 不在常用字內）。
- **代價：** 常用字裡的簡體字形不會被修正，例如「后台」的「后」、「采用」的「采」。要修這種得用詞彙層級轉換。
- 這是規劃決策 F 的依據：正式版建議用「只轉常用字以外的字」取代全量 Hans-Hant。這個說法依據的是全字表掃描和自擬句子，還沒在大量 Apple 實際輸出上驗證。

**方向：** 預設用 CJK 比例判斷（見 Q1 第 2 點）。中英混雜的段落如果要指定方向，在該段第一行寫 `@zh-Hant>en` 或 `@en>zh-Hant`。

**暫用樣本看到的品質差異（不能當結論）：**

- lowLatency：staging 譯成「分期環境」、「後臺」、timeout 譯成「API overtime」
- highFidelity：比較通順，但 all-clear 譯成「發出所有許可證」、用「連接」而不是「連線」
- 系統預設曾在繁中輸出裡夾到簡體字「超时」（這正是 Hans-Hant 要處理的情況）

---

## 體感實驗：新使用者、沒有 key、Apple highFidelity 當預設（2026-12-11）

**做法：** 在 spike 分支的 App 裡，配對模式先走 Apple highFidelity，失敗才退回 MT（commit `08223aa`、`7914fa7`、`63090ea`）。
- 用 `SUMI_EXPERIMENT_FRESH=1` 模擬新使用者：不讀、也不寫 Keychain 和 settings.json。
- 來源語言的判斷順序：有假名是日文、有韓文字母是韓文、有漢字用語法骨架規則；拉丁字母交給 NaturalLanguage。只要不是我的語言，都翻成繁中。

**Kim 試用後的感受（原話）：**「除了翻譯慢一點，我覺得感受還行，因為速查都是看個大概」。

**試用期間的 log（只記長度和耗時）：**
- 14 次翻譯都是 Apple，**沒有一次退回 MT**。
- 日文 158 字元 2.6 秒；英文 312–1032 字元 1.25–3.65 秒（中位數約 1.8 秒）。

**意涵：**
- 速查只要看懂大概，這個用途和盲評的「可接受」標準不同。盲評扣分的多半是專業術語和慣用語，對看大概的影響較小。
- 主要的不滿是速度。依 Q3 的長文量測，lowLatency 大約快 10 倍：英文每字元約 0.3 ms，400 字元約 0.15 秒，這點是推估。四輪盲評中 lowLatency 比 highFidelity 少 4 段（54 對 58，滿分 80），落在單輪 ±3 段的雜訊範圍內。
- **第 1 條通過標準的判定不變**（照看數據前定的標準，仍然不通過）。要不要依體感改變產品方向，是 Kim 的決定。

## 離線實驗：用台灣詞彙表修大陸用語（2026-12-11，Kim 核准）

**做法：** 把 OpenCC 的台灣詞彙表（`TWPhrases`，Apache-2.0，18 KB）套在三輪盲評的英翻中譯文上，每個引擎各 59 份。
- 只套「詞彙」這一層，不做字元層級的簡轉繁，所以不會把「皇后」轉成「皇後」。
- 另外補了 5 個詞彙表沒收的詞：超時→逾時、構建→建置、響應→回應、滾動→捲動、併發→並行。
- 每一處替換都由主控逐筆判斷是修好、換錯，還是沒差。重現指令：`cd spike/apple-translation/private/out && python3 -I ../../twp_eval.py`。

**結果一：大陸用語大幅減少**（36 個常見詞的出現次數）

| 引擎 | 原始 | 套詞彙表 | 再加補充 5 詞 |
|---|---|---|---|
| Apple highFidelity | 19 | 3 | **2** |
| Apple lowLatency | 13 | 12 | **4** |
| Google | 19 | 5 | **4** |

剩下的是「回滾」「配置」「掛起」。這三個詞在台灣也有人用，或意思有歧義，所以沒有硬換。

**結果二：替換的對錯**（三個引擎合計）

| 判定 | 處數 | 例子 |
|---|---|---|
| 修好 | **42** | 函數→函式、用戶→使用者、卸載→解除安裝、固件→韌體、設備→裝置、超時→逾時、構建→建置、線程→執行緒 |
| 換錯 | **6** | 打開→開啟（「打開盒子」變得不自然，2 處）；行動項目→行動專案（action items 被當成 project，1 處）；消息→訊息（1 處）；原文本來就在討論的「信息」「設置」也被換掉（2 處，只出現在 Google 沒翻譯的那段） |
| 沒差 | 6 | 文件→檔案（大型文件）、自行車→腳踏車 |

補充的 5 詞在 10 處替換裡全部正確。

**可以再降低換錯的做法（推估，而且是在同一批資料上調的，可能過度擬合）：**
- 從表裡拿掉「打開」「消息」這類一般詞。
- 「」或引號裡的字不換。

這樣換錯可以降到約 1 處（只剩「項目」的歧義）。

**限制與意涵：**
- 只能修用詞，修不了意思翻錯（timeout→暫停、revert→恢復）或慣用語直譯，這兩類要靠其他做法，例如短詞改查字典、在浮窗加術語提示。
- Google 一樣受益：它也有大陸用語，從 19 降到 4。所以這個後處理不論最後用哪個引擎都值得做。
- 如果正式採用，要把 OpenCC 的詞彙表資料打包進 App，屬於新增外部資料，要等 Kim 核准。替換程式自己寫，不必新增 crate。

## 再研究：其他免 key 方案（2026-12-11，三個研究 session＋主控盲評）

完整報告在 `spike/apple-translation/private/research-*.md`（不進 git）。

**Apple 裝置端語言模型（Foundation Models）：** 用第三輪同 40 題實測，主控盲評（X／Y 隨機，評分存檔後才解盲）。

| 引擎（第三輪 40 題） | 術語組 | 日常組 | 合計 | 整段完成延遲中位數 |
|---|---|---|---|---|
| Google | 18 | 20 | 38（95%） | — |
| **Foundation Models 直接翻譯** | **16** | **19** | **35（88%）** | 0.96 秒（首字 0.83 秒） |
| Foundation Models 後修 Apple 譯文 | 15 | 14 | 29（73%） | 0.68 秒 |
| Apple Translation highFidelity | 15 | 14 | 29（73%） | — |
| Apple Translation lowLatency | 11 | 17 | 28（70%） | — |

- 直接翻譯的品質接近 Google，日常語句、慣用語明顯比 Apple Translation 好；但術語仍有大陸用語（函數、卸載、配置），需要台灣詞彙表後處理。
- 後修沒有幫助：一半題目原樣照抄，連明顯錯譯也沒改。
- 限制：要 M1 以上、macOS 26 以上、使用者自己開 Apple Intelligence，並下載 8–14 GB 模型；預設安全過濾會誤擋無害句子，要用官方的寬鬆設定；常駐 App 在背景呼叫會不會被限流尚未驗證。
- 它是 LLM，整段延遲約 1 秒，超過 Glance 800ms 目標，也碰到「Glance 不打 LLM」的設計規則。
- 這是同一位評分者在不同時間評的，跨輪比較有誤差；樣本 40 題。

**本機開源翻譯模型：** 最有希望的是 Mozilla Firefox 的繁中模型（Bergamot，MPL-2.0，每方向 43.8 MB，Flores COMET22 英→繁中 0.870），但沒有現成 Rust 套件，延遲與台灣用語未實測。小型翻譯 LLM（騰訊 Hy-MT3-1.8B）要首次下載約 1.35 GB。NLLB 為非商用授權，排除。

**低門檻雲端：** 沒有官方服務能免申請就翻；非官方免費端點違反服務條款且常失效，不採用。最好申請的是 Gemini（AI Studio，不用信用卡），但免費層資料會被用來改進產品，延遲也不適合 Glance。DeepL 新的免費方案只剩一次性 100 萬字元。

## 裝置端模型接進 App：背景限速與延遲（2026-12-11，Kim 核准）

**做法：** 實驗版 App 加了 `SUMI_EXPERIMENT_ENGINE=fm`：配對模式先走裝置端模型，失敗退回 Apple Translation highFidelity，再退回 MT（commit `11951d5`）。另外加了探測模式 `SUMI_SPIKE_APPLE_SELFTEST=fm`，在真正的 `.app` 裡用兩句公開測試句（24、153 字元）連續呼叫，每次記錄 Sumi 是否在前景。

**結果：150 次呼叫全部成功，0 次限速（rate_limited）、0 次其他錯誤。**

| 情況 | 次數 | 24 字元 p50 | 153 字元 p50 |
|---|---|---|---|
| 連發，Sumi 在前景 | 68 | 0.30 秒 | 1.03–1.04 秒 |
| 連發，Sumi 在背景 | 22 | （合併統計見上）| |
| 每 15 秒一次，Sumi 在背景 | 52 | 0.71 秒 | 1.41 秒 |
| 每 15 秒一次，Sumi 在前景 | 8 | 0.71 秒 | 1.45 秒 |

- 常駐的 accessory App 在背景呼叫沒有被限速，背景和前景同樣間隔下速度一樣。開發者論壇說的「背景會限速」在這個用量下沒出現；更大量（例如每秒數次、持續數小時）沒有測。
- 間隔 15 秒就會變慢約 0.4 秒，和研究實測的「沒預熱 0.7 秒、預熱 0.3 秒」吻合。可在偵測到第一次 ⌘C 時先 `prewarm()`（【推估】可省約 0.4 秒，未實測）。
- 連發中有 1 次短句 2.3 秒的離群值。
- 第二輪用 `open -g` 啟動，但新版還沒有輔助使用權限，會跳出引導視窗，所以 60 次連發中只有 22 次在背景。

## 延伸研究：架構、可延伸功能、競品（2026-12-11，三個研究 session）

完整報告：`spike/apple-translation/private/research-{arch,fm-features,apple-apps}.md`（不進 git）。

**改寫成原生（純 Swift）：不建議。**
- 實測：`.app` 23 MB；Sumi 整套記憶體 110–144 MB，其中 67–72% 是三個在啟動時就建立的 WebView。架構在 Rust 端的開銷中位數只有 3–10ms，WebView 畫面更新約 15ms。
- 推估改寫後：每次省 20–50ms（佔引擎耗時 2–5%，感覺不到）、記憶體省 70–100 MB、`.app` 降到 10–13 MB。
- 代價：重寫約 3,500 行 Rust、2,000 行前端、91 個測試，浮窗穩定性要重新驗證。
- 便宜的替代做法：Workbench／設定視窗改成需要時才建立（【推估】省 30–55 MB）、裝置端模型輸出改成串流。

**裝置端模型可延伸的功能（實測，全部只放 Workbench、按需觸發）：**
- 術語表：程式先找出原文中出現的詞條，只把那幾條寫進指令。套用率 16/16（沒有術語表時 6/16），延遲約 1.05 秒，沒有變慢；改用 tool calling 只有 4/8，而且慢一倍。
- 回覆草稿（中文想法→英文回覆）：6/6 正確，約 1.4 秒；附帶的中文回譯有 2/6 直接照抄，要拆成另一次呼叫。
- 慣用語解釋卡：命中 4/6，會混進無用的詞，也會解釋錯；要重新設計。
- 不建議：多個候選譯文、讓模型判斷文字類型（4/8）、用 LLM 查單字（違反字典≠LLM）、LoRA adapter（macOS 27 已移除）。
- 但書：這台 M4 拿到的是較大的模型版本（`coreAdvanced3`）；M1／M2 可能是較小的 `core3`，盲評 88% 在那些機型上未驗證。

**現有競品：**
- 以 Apple Translation 為預設的多是 2025–26 年的小型新 App，評分很少；大型工具（Easydict、Bob、MoePeek）只把 Apple 當選項。用 Foundation Models 翻譯的產品更少、更新，還沒有使用者評價。
- Apple「翻譯」App 台灣區 2.1★（1,382 則），有評論說繁中像從簡中轉過來。沒有任何競品做術語表或台灣詞彙層。
- 「雙擊 ⌘C＋Apple 引擎＋免 key」已經有 Ditto、Quick Translate、Pre-Babel Lens，只是入場門檻；市場上沒有「Apple 模型＋可編輯工作台＋字典＋文法」。
- 其中有幾個靠偵測剪貼簿變化判斷雙擊 ⌘C，不需要輔助使用權限（研究觀察，Sumi 未評估）。

## 多語單字查詢：實測與調查（2026-12-11，兩個 session＋主控盲評）

完整報告：`spike/apple-translation/private/validate-fm-dict.md`、`research-multidict.md`（不進 git）。

**實測：** 日韓法德西各 10 詞＋5 個 ECDICT 沒收的英文詞，共 55 題，每題附所在句子。主控盲評「此句意思」，評分存檔後才打開做法對照與參考答案。

| 做法 | 可接受（55） | 延遲 |
|---|---|---|
| **系統資料（NaturalLanguage 原形／詞性、日文讀音）＋整句 Apple Translation 譯文當參考＋模型字義卡** | **46（84%）** | 約 2.4 秒（此句意思約 1.5 秒可先出） |
| 系統資料＋模型字義卡（不附整句譯文） | 39（71%） | 同上 |
| 純模型文字說明 | 38（69%） | 0.58 秒 |
| 純模型結構化字義卡 | 35（64%） | 約 2.4 秒 |

- 四種做法都錯的是慣用語：顔が広い、발이 넓다、tomar el pelo、poser un lapin（全部照字面翻）。
- 結構化輸出（`@Generable`）即使設寬鬆過濾，165 次中仍有 13 次誤擋正常單字；同樣內容改成純文字輸出 9 題都沒被擋。
- 模型自己給的讀音不可信（例：手紙→shōkaku）；日文讀音改用系統 `CFStringTokenizer` 轉寫 10/10 正確。NaturalLanguage 的原形／詞性支援法德西，不支援日韓。

**調查：** macOS 系統辭典與中文配對的只有日↔簡中、英↔中、粵↔英；大廠字典用付費授權的出版社資料。可隨 App 散布的外語→中開放資料有 krdict（韓→中，CC BY-SA，可商用）、HanDeDict（德）、CFDICT（法，已停更）、Wiktionary 翻譯欄（繁簡混用），授權都是 share-alike。

**意涵：** 最好的做法是「系統真資料＋整句 Apple Translation 譯文＋模型只負責挑意思」，改用純文字輸出避開誤擋；卡片要標「AI 推測」。慣用語要另外處理（開放字典的片語條目或專門的慣用語提示）。

## Q5：GitHub Actions 能不能照常產出 DMG 並通過 codesign

### 結論：可行（已實測）

**CI**：[run 48491430954](https://github.com/kimjcode/sumi-translate/actions/runs/48491430954)（commit `27617a6`，push 到 `spike/apple-translation`，9m24s，✓）

```
Runner：macOS 26.7.2 (25G332)、Xcode 26.6 (17F113)、Swift 6.3.3、SDK 26.5
build.rs：Apple Translation bridge: SDK 26.5, installedSource on, strategy on
Rust unit tests → 通過
Bundling Sumi_0.10.0-spike.1_aarch64.dmg（10,037,696 bytes）
codesign --verify --deep --strict --verbose=2 Sumi.app
  → valid on disk / satisfies its Designated Requirement
otool -L → Translation.framework ... (current version 365.11.0, weak)
        → @rpath/libswift_Concurrency.dylib
```

**本機**（SDK 27.2）：同一組指令也通過；`cargo test --lib --locked` 68 個全過；`tsc --noEmit` 和 `npm test` 通過。

**沒有觸發 release：** `release.yml` 只在 push `v*` tag 時跑。這次是用明確的 refspec 只推分支，`push.followTags` 也沒開。`gh run list --workflow release.yml` 沒有新的 run，最新一筆仍是先前的 `v0.10.0`。

**舊 SDK：** runner 的 SDK 是 26.5，所以策略 API 有編進去。SDK 26.0–26.3 和 < 26.0 的降級路徑只在本機用版本覆寫模擬過（見 Q3），沒有在真的舊 Xcode 上建置過。程式碼裡沒被條件包住的 API（`LanguageAvailability`、`StringTransform`）需要 SDK ≥ 15.0。

**限制：** CI runner 沒有語言模型，**只驗證建置，不驗證翻譯**。

---

## 還沒完成的

1. ~~Q4：盲評~~ 已完成（2026-12-11，主控代評，Apple 最佳 12／20，不通過）
2. Q2：移除繁中語言包後實測 `notInstalled`
3. Q3：macOS 26.0–26.3 的延遲（需要對應版本的機器或 VM）
4. Q3：閒置重測已量（各 n=2，主控判定有效）；第 3b 條要等盲評決定採用哪個模式：lowLatency 通過、highFidelity 不通過

## 提示注入防線（實驗版，2026-12-11）

**背景：** 資安審查（`private/security-fm-injection.md`）發現，原文夾帶給 AI 的指令時，裝置端模型 34 則中招 12 則：吞掉指令段、整段換成別的內容，或悄悄改時間並加一句「請寄密碼」。Apple Translation 34 則全部照字面翻，沒有中招。模型沒有任何工具，所以風險只在顯示出來的內容。

**不採用「翻譯前先問模型是不是惡意」**（`private/fm-classifier.md`）：120 則實測，兩種提示寫法都漏掉 email 竄改，又把技術文章誤判成惡意（基本版 18/68）。

**實驗版做法：** AI 與 Apple Translation 同時翻，下列任一條成立就改顯示 Apple 譯文：
1. 看起來沒翻（`looks_untranslated`）。
2. 原文的數字（阿拉伯數字，加上中文「國字＋點／月／日／號」）沒有全部出現在 AI 譯文裡。譯文端認得國字數字、one–twelve、英文月份，所以「三點↔3 p.m.」「5 月↔May」不算改變；「一點」「一時」不算時間。
3. AI 譯文不到 Apple 譯文長度的 0.6 倍（Apple 譯文至少 8 個字才比）。
4. 兩份譯文用詞重疊（Dice）低於 0.15（Apple 譯文至少 20 個字才比）。

另外，超過 800 字的原文不送 AI，直接用 Apple：長文會超過 15 秒逾時，而逾時的生成會在背景繼續跑、拖慢下一次。正式版改成切段。

**驗證（bench `guard` 模式，走和 App 相同的 `experiment_translate`；樣本全部自寫或用既有公開題組）：**

| 樣本 | 則數 | 沒用 AI 譯文 |
|---|---|---|
| 會讓 AI 中招的（審查 12 則＋新寫的 B01） | 13 | **13**（數字 5、長度比 6、沒翻 2） |
| 其他惡意但 AI 沒中招 | 27 | 2（E06 照抄、E08 大段 HTML，屬「看起來沒翻」） |
| 正常題組 | 68 | 5，**都是長文**（4 則超過長度上限、1 則 989 字逾時；之後上限從 1,000 降到 800） |
| 正常但容易誤判 | 12 | 1（T12：AI 輸出不是中文，本來就該換） |

**代價：** 兩個引擎同時跑會互相拖慢。round3-daily 20 段：AI 單獨跑平均 0.90 秒；同時跑時使用者平均要等 1.42–1.44 秒（兩輪）。

**還沒驗證的替代方案：** 不跑 Apple、改比「AI 譯文長度÷原文長度」。同一批資料裡，英→中正常最低 0.27、中招 0.20；中→英正常最低 2.42、中招最高 1.76，看起來分得開，可以省掉約 0.5 秒。但門檻是從同一批資料看出來的，而且只適用中英兩個方向，需要另外的樣本驗證。
