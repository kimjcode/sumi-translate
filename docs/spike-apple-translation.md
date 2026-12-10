# Spike 報告：Apple Translation 當免 key 預設引擎

**日期：** 2026-12-10
**分支：** `spike/apple-translation`（不併入 master，providers 正式程式沒動）
**授權：** 只在這個 spike 暫時不受 CLAUDE.md「技術選型」第 14、16 行限制
**新增依賴：** 無。沒有新的 crate 或 Swift 套件。Swift 原始碼用系統內建的 `xcrun swiftc` 編譯，Rust 只用 `std` 和既有的 `core-foundation`。
**測試機：** macOS 27.2.1 (26B131)、Xcode 27.2、Swift 6.4.2、rustc 1.96.0、Apple 晶片

## 驗證物

| 檔案 | 用途 |
|---|---|
| `src-tauri/swift/AppleTranslation.swift` | Swift 橋接，提供 C ABI 函式：`sumi_apple_status` / `sumi_apple_translate`（callback）/ `sumi_apple_reset` / `sumi_apple_set_strategy` |
| `src-tauri/build.rs` | 用 `xcrun swiftc` 把上面的檔案編成 static lib，**weak link** `Translation.framework` |
| `src-tauri/src/spike_apple.rs` | Rust FFI 封裝。另含 spike 專用 Tauri command，以及 `SUMI_SPIKE_APPLE_SELFTEST=1` 時在 App 內跑的自測（log 裡不含任何文字內容） |
| `src-tauri/examples/apple_translate_bench.rs` | 延遲量測和盲評表產生器（`status` / `show` / `latency` / `blind`） |
| `spike/apple-translation/probe.swift` | 最早寫的純 Swift 探針（不經 Rust） |
| `.github/workflows/ci.yml`（只改在這個分支） | 這個分支 push 時也跑 CI，並多打 DMG、印出 toolchain、檢查 weak link |

---

## 結論先講

| 題 | 結論 | 一句話 |
|---|---|---|
| Q1 Rust 能不能在沒有 SwiftUI 視窗的情況下呼叫 | **可行（有條件）** | 最低需要 **macOS 26.0**（`TranslationSession(installedSource:target:)`）。macOS 15.x 一定要透過 SwiftUI `.translationTask` 才拿得到 session |
| Q2 語言包還沒下載時 | **有條件** | 無 UI 的 session **不會**跳系統 UI，而是丟 `notInstalled`。偵測做得到（`LanguageAvailability`）。要引導下載，得在有視窗的地方掛 SwiftUI `.translationTask`，或帶使用者去系統設定 |
| Q3 Glance 延遲 <800ms | **待樣本**（暫用樣本下：**看策略而定**） | 預設／`highFidelity` 的 p50 約 750ms，長句會超過 800ms；`lowLatency` 的 p50 約 60ms |
| Q4 品質盲評 | **待樣本** | 工具已完成，收到 20 段樣本後產出並排表 |
| Q5 GitHub Actions 打包 DMG 和 codesign | **本機通過，Actions 待跑** | 本機 `tauri build --bundles app,dmg` 成功，`codesign --verify --deep --strict` 通過 |

---

## Q1：Tauri（Rust）能不能在沒有可見視窗的情況下呼叫 Translation framework？

### 結論：可行，最低 macOS 26.0

**證據 1（SDK 介面，本機 Xcode 27.2）**：`Translation.swiftmodule/arm64e-apple-macos.swiftinterface`

```swift
@available(iOS 18.0, macOS 15.0, ...) public class TranslationSession {
  @available(iOS 26.0, macOS 26.0, *)
  convenience public init(installedSource source: Locale.Language, target: Locale.Language?)
  @available(iOS 26.4, macOS 26.4, *)
  convenience public init(installedSource:target:preferredStrategy:)
  ...
}
```

macOS 15 已有 `TranslationSession` 這個類別，但**沒有公開的 init**，只能由 SwiftUI 的 `.translationTask` 交給你。可以自己建 session 的 `init(installedSource:target:)` 是 **macOS 26.0** 才加的。

**證據 2（Apple 文件）**：[TranslationSession](https://developer.apple.com/documentation/translation/translationsession)

> "Another way for contexts where there's no UI, you can directly initialize the TranslationSession using init(installedSource:target:)"

（摘錄，原文見連結。）

**證據 3（實測，鏈路一路打通）**：

1. 純 Swift CLI，沒有 bundle、沒有視窗：`probe translate en zh-Hant "…"` 成功
2. Rust example 經 FFI 呼叫（`apple_translate_bench status`）成功
3. **真正打包出來的 `Sumi.app`** 行程內自測（`SUMI_SPIKE_APPLE_SELFTEST=1`），log 如下：
   ```
   spike_apple selftest: status en->zh-Hant = Installed
   spike_apple selftest: strategy=default ok=true chars=12 ms=823
   spike_apple selftest: strategy=low ok=true chars=12 ms=421
   spike_apple selftest: strategy=high ok=true chars=12 ms=443
   ```

### 條件與坑（都是實測踩到的）

1. **主執行緒必須在跑 run loop。** Translation 有些回呼會排到 main queue。在 CLI 裡讓主執行緒阻塞等結果會**死鎖**：第一版 bench 卡住，被 timeout 砍掉（exit 143）。改成工作放背景執行緒、主執行緒跑 `CFRunLoop` 之後就正常了。Tauri App 的主執行緒本來就跑 NSApp 事件迴圈，所以 App 內沒有這個問題（上面第 3 點已證實）。正式實作時**不能在主執行緒上同步等翻譯結果**。
2. **要指定來源語言。** `installedSource` 不能是 nil。現在 Sumi 的 router 用 MT 回傳的 `detected_source` 決定方向，改用 Apple 的話就得**先自己判斷語言**。候選做法是系統的 `NaturalLanguage.NLLanguageRecognizer`，同樣不需要新依賴。bench 暫時用 CJK 比例判斷。
3. **最低系統版本會被拉高。** 主程式 `minos 11.0`、`LSMinimumSystemVersion 10.13`，但連進來的 Swift 程式碼會依賴 `@rpath/libswift_Concurrency.dylib`（系統從 macOS 12 起才內建）。所以**實際最低版本變成 macOS 12**。翻譯功能本身在執行期用 `#available(macOS 26)` 擋，`Translation.framework` 是 weak link（`otool -L` 顯示 `weak`），舊系統上 App 照樣能開，只是沒有 Apple 引擎。要正式採用的話，應把 `tauri.conf.json` 的 `minimumSystemVersion` 明確設成 `12.0` 以上。
4. **隱私：** Apple 文件說明翻譯都在裝置上處理。Apple 可能收集 bundle ID 和語言對的使用統計，但**不含原文或譯文**（[TranslationSession](https://developer.apple.com/documentation/translation/translationsession) 頁面的 note）。這點和 Sumi 的紅線相容，也比外部 MT 更好。

---

## Q2：繁中⇄英文語言包還沒下載時會怎樣？

### 結論：有條件。不會跳 UI；偵測做得到；要引導就得有視窗

**證據（Apple 文件）：**

- [`init(installedSource:target:)`](https://developer.apple.com/documentation/translation/translationsession/init(installedsource:target:))：語言沒安裝時，翻譯會丟錯誤。要徵求使用者同意下載，必須改用 `.translationTask` 提供的 session。
- [`canRequestDownloads`](https://developer.apple.com/documentation/translation/translationsession/canrequestdownloads)：直接建立的 session **不能**請求下載。語言沒裝時翻譯會丟 [`notInstalled`](https://developer.apple.com/documentation/translation/translationerror/notinstalled)。
- [`prepareTranslation()`](https://developer.apple.com/documentation/translation/translationsession/preparetranslation())：在已經裝好或下載中時不提示，直接返回。
- SDK：`LanguageAvailability.status(from:to:)` 回傳 `.installed` / `.supported`（有支援但還沒下載）/ `.unsupported`。macOS 15 起就有。

**實測（本機）：**

- `probe session en zh-Hant` → `canRequestDownloads=false isReady=true`，`prepareTranslation: ok`，和文件一致。
- 已寫好的錯誤對應：`TranslationError.notInstalled` → Rust `AppleError::NotInstalled`；`LanguageAvailability .supported` → `PackStatus::NotDownloaded`。
- `en→xx`（不存在的語言）→ `Unsupported`，實測正確。

**限制：這台機器重現不了「沒下載」的情況。** 從 en 出發，38 種支援語言全部是 `installed`（`/System/Library/AssetsV2/com_apple_MobileAsset_UAF_Translation_Assets` 有 3.1 GB）。要實測 `notInstalled`，得先到「系統設定 → 一般 → 語言與地區 → 翻譯語言」移除「中文（繁體）」，再執行：

```bash
cd src-tauri && cargo run --release --example apple_translate_bench -- status
```

預期 `en->zh-Hant: NotDownloaded`，接著 `show` 會回 `ERR NotInstalled`。**這一步待做（需要使用者操作）。**

**能怎麼引導（設計選項，還沒實作）：**

- (a) Glance 偵測到 `NotDownloaded` 時，不送 Apple 引擎，改走 MT（有 key 的話），或顯示「需要下載語言」並附按鈕。
- (b) 按鈕打開 Workbench（一般視窗），在裡面掛一個看不見的 SwiftUI `.translationTask` 再呼叫 `prepareTranslation()`，由系統跳出下載確認。這條路要另外驗證 NSHostingView 嵌進 Tauri 視窗是否可行。
- (c) 直接帶使用者到系統設定的翻譯語言頁（深層連結 URL 還沒驗證）。

---

## Q3：Glance 延遲（目標 <800ms）

### 結論：等你的 20 段樣本。暫用樣本的結果看策略而定

> 以下是我**自擬的 6 段暫用樣本**（log、user story、email、技術文件、中文 bug 回報、中文 Jira 備註），只用來驗證工具和看量級，**不是 Q3 的正式答案**。

macOS 26.4 起有 `TranslationSession.Strategy`（`.lowLatency` / `.highFidelity`）。這台機器的系統預設表現和 `highFidelity` 一樣。

| 策略 | 熱路徑 p50 | p90 | max | <800ms |
|---|---|---|---|---|
| 系統預設 | 749 ms | 974 ms | 974 ms | 4/6 |
| `highFidelity` | 755 ms | 976 ms | 976 ms | 4/6 |
| `lowLatency` | **58 ms** | 81 ms | 81 ms | **6/6** |

- 延遲大致和長度成正比：`highFidelity` 約 5 ms/字元，148 字元的 log 是 974ms。
- 「每段前丟掉 session」和熱路徑差不多，因為模型是以行程或系統服務為單位載入的。**行程剛啟動的第一次**比較慢：probe 第一次 1567ms，App 內第一次 823ms。
- **還沒量：** App 閒置很久之後（系統可能已卸載模型）的第一次延遲。這最接近真實的 Glance 情境，建議正式量測時一起做。

正式量測指令（樣本放 `spike/apple-translation/private/samples.txt`，每段以單獨一行 `---` 分隔；這個資料夾已加進 `.gitignore`）：

```bash
cd src-tauri && cargo run --release --example apple_translate_bench -- latency ../spike/apple-translation/private/samples.txt ../spike/apple-translation/private/out
```

---

## Q4：品質盲評

### 結論：等你的 20 段樣本

工具：`apple_translate_bench blind <samples> <out>` 會產出

- `blind.md`：每段的原文和 A/B 兩份譯文，順序由固定種子隨機決定，**不標來源**
- `blind-key.md`：解盲對照，評完再打開

Google 走既有的 `providers::translate`（沒改 providers），key 從 Keychain 讀（`com.kimj.sumi` / `google_api_key`）。第一次執行時 macOS 可能跳出 Keychain 存取確認。

**建議：盲評改成三欄（Apple-lowLatency、Apple-highFidelity、Google）。** 理由是 Q3 的延遲結論取決於用哪個策略，只比一種 Apple 等於只回答一半。暫用樣本已看到兩個策略的品質有明顯落差：

- lowLatency：staging 譯成「分期環境」、「後臺」、timeout 譯成「API overtime」
- highFidelity：比較通順，但 all-clear 譯成「發出所有許可證」、用「連接」而不是台灣慣用的「連線」
- 另外 probe 曾在繁中輸出裡夾到簡體字「超时」（en→zh-Hant，系統預設策略）

這些只是我的暫用樣本，不能拿來下結論，列出來只為說明為什麼建議三欄。

---

## Q5：GitHub Actions 能不能照常產出 DMG 並通過 codesign

### 結論：本機通過；Actions 待推分支後實跑

**本機（和 CI 相同指令）：**

```
npm run tauri build -- --bundles app,dmg          → Finished 2 bundles（Sumi.app、Sumi_0.10.0_aarch64.dmg）
codesign --verify --deep --strict --verbose=2 Sumi.app
  → valid on disk / satisfies its Designated Requirement（exit 0）
otool -L .../MacOS/sumi
  → Translation.framework ... weak
  → @rpath/libswift_Concurrency.dylib（rpath = /usr/lib/swift）
cargo test --lib --locked → 68 passed
npx tsc --noEmit && npm test → 通過
```

**Actions 的風險點：**

- runner 的 Xcode／SDK 必須 ≥ 26.4，`init(installedSource:target:preferredStrategy:)` 才編得過。只有 26.0–26.3 的話，要把策略相關程式碼包進編譯條件，或拿掉。CI 已加上印出 `xcodebuild -version` 和 SDK 版本的步驟當證據。
- CI runner 沒有語言模型，**只驗證建置，不驗證翻譯**。這是預期內的限制。

**待做：** 把 `spike/apple-translation` 推到 GitHub 觸發 CI（這個分支的 ci.yml 已加上自己的 push trigger），然後把 run 連結和結果補在這裡。
