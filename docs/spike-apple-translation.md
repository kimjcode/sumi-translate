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
| Q3 Glance 延遲 <800ms | **待正式樣本**；暫用樣本下**看策略和系統版本而定** | 26.4 以上：lowLatency 可以達標，highFidelity（也就是預設）長句和閒置後第一次都會超標。26.0–26.3 沒量 |
| Q4 品質盲評 | **待樣本** | 三欄工具（Apple 低延遲、Apple 高品質、Google）已完成，Apple 欄一律套 Hans-Hant |
| Q5 GitHub Actions 打包 DMG 和 codesign | **可行（已實測）** | [CI run 48491430954](https://github.com/kimjcode/sumi-translate/actions/runs/48491430954) 通過：DMG 產出、`codesign --verify --deep --strict` 通過、Translation 是 weak link |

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

### 26.4 是 SDK 門檻還是執行期門檻？兩者都是

`TranslationSession.Strategy`、`init(installedSource:target:preferredStrategy:)`、`LanguageAvailability.preferredStrategy` 在 SDK 都標成 `@available(macOS 26.4, *)`（見 Q1 證據 1）：

- **編譯期：** SDK < 26.4 根本沒有 `Strategy` 這個型別，程式碼編不過。現在用 build.rs 偵測 SDK 版本後才定義 `SUMI_SDK_STRATEGY`；沒定義時降級成「一律用系統預設」。SDK < 26.0 時連 `installedSource` 都沒有，再降級成「Apple 引擎不可用」。三種情況都在本機用 `SUMI_FORCE_SDK_VERSION=15.5 / 26.0 / 27.2` 模擬建置過，全部通過。
- **執行期：** 就算用新 SDK 編譯，執行在 macOS 26.0–26.3 時符號也不存在，要靠 `#available(macOS 26.4, *)` 擋，擋下時回到系統預設。

所以 Q3 要分兩種情況：

| 系統 | 可選策略 | 本 spike 量到的 |
|---|---|---|
| macOS 26.0–26.3 | 不能選，只有系統當時唯一的行為 | **沒量**。這台是 27.2，需要 26.0–26.3 的機器或 VM 才量得到。當時的單一模型比較接近哪一種策略，無法從文件推斷 |
| macOS 26.4 以上 | lowLatency / highFidelity；**預設 = highFidelity** | 本機實測：`LanguageAvailability().preferredStrategy` 和預設 session 的 `preferredStrategy` 都回 `highFidelity` |

### 26.4 以上的延遲

> 以下句子都是**自擬的暫用樣本**，不是你提供的 20 段，Q3 正式答案要等樣本。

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

正式量測指令（樣本放 `spike/apple-translation/private/samples.txt`，這個資料夾在 `.gitignore` 裡）：

```bash
cd src-tauri && cargo run --release --example apple_translate_bench -- latency ../spike/apple-translation/private/samples.txt ../spike/apple-translation/private/out
```

---

## Q4：品質盲評

### 結論：等樣本（短詞、log、中翻英、中英混雜）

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

所以盲評時，key 檔標了「Hans-Hant 有改動」的段落，請特別留意是修正還是改錯。正式採用時，可以考慮換成詞彙層級的轉換（例如專案已經在字典建置用的 OpenCC），那會是新依賴的決策。

**方向：** 預設用 CJK 比例判斷（見 Q1 第 2 點）。中英混雜的段落如果要指定方向，在該段第一行寫 `@zh-Hant>en` 或 `@en>zh-Hant`。

**暫用樣本看到的品質差異（不能當結論）：**

- lowLatency：staging 譯成「分期環境」、「後臺」、timeout 譯成「API overtime」
- highFidelity：比較通順，但 all-clear 譯成「發出所有許可證」、用「連接」而不是「連線」
- 系統預設曾在繁中輸出裡夾到簡體字「超时」（這正是 Hans-Hant 要處理的情況）

---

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

1. Q3、Q4：等 20 段樣本（短詞、log、中翻英、中英混雜）
2. Q2：移除繁中語言包後實測 `notInstalled`
3. Q3：macOS 26.0–26.3 的延遲（需要對應版本的機器或 VM）
4. Q3：只用 lowLatency 的乾淨閒置測試（現在的 495ms 偏低）
