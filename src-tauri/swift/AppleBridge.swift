// Apple 本機引擎的 C ABI 橋接（D14）：Apple Translation、裝置端語言模型（Foundation Models）、
// NaturalLanguage 語言辨識、繁中後處理。由 build.rs 以 `xcrun swiftc` 編成 static lib 連進 sumi_lib；
// Rust 端見 src/providers/apple_ffi.rs。
//
// 紅線：
// - 此檔不寫任何 log（不可含剪貼簿內容）。
// - 翻譯用的模型 session 永遠不給工具（tool calling、檔案、網路、捷徑都不行）；輸出只當純文字。
// - 只用裝置端 SystemLanguageModel，絕不用 Private Cloud Compute（那是雲端）。
//
// 編譯條件（build.rs 依 SDK 版本定義）：
//   SUMI_SDK_INSTALLED_SOURCE：SDK ≥ 26.0（無視窗的 TranslationSession(installedSource:target:)）。
//   SUMI_SDK_STRATEGY：SDK ≥ 26.4（highFidelity 策略）。
// Translation／FoundationModels 都是 weak link：舊系統能啟動，執行期由 #available 擋。
//
// 執行緒：所有翻譯都在 Task.detached 跑、以 callback 回報，呼叫端不會被卡住。
// 同步函式（狀態查詢）內部等待一律有逾時；Rust 端不在主執行緒呼叫它們（Apple Translation 在主執行緒同步等會死鎖）。
import Foundation
import NaturalLanguage
import Translation
#if canImport(FoundationModels)
import FoundationModels
#endif

public typealias SumiTranslateCallback = @convention(c) (
    UnsafeMutableRawPointer?, Int32, UnsafePointer<CChar>?
) -> Void

// 狀態碼（與 Rust 端 apple_ffi.rs 一致）
// 0 ok · 1 not_installed · 2 unsupported · 3 os_too_old · 4 other
// 裝置端模型另加：5 model_unavailable · 6 rate_limited · 7 guardrail · 8 context_exceeded · 9 unsupported_language
private let kOK: Int32 = 0
private let kNotInstalled: Int32 = 1
private let kUnsupported: Int32 = 2
private let kOSTooOld: Int32 = 3
private let kOther: Int32 = 4

/// 同步查詢的等待上限（語言包狀態）。超過就當「不支援」，讓呼叫端退到下一個引擎。
private let kSyncWaitSeconds: Double = 2.0

private func reply(_ cb: SumiTranslateCallback, _ ctx: UnsafeMutableRawPointer?, _ code: Int32, _ s: String) {
    s.withCString { cb(ctx, code, $0) }
}

// MARK: - Apple Translation

#if SUMI_SDK_INSTALLED_SOURCE
/// 依（策略, 來源, 目標）快取 session（第二次起是熱路徑）。策略由每次呼叫自己帶，
/// 沒有全域策略設定：注入防線的參照（lowLatency）與顯示用（highFidelity）可同時跑、互不干擾。
@available(macOS 26.0, *)
private actor SessionCache {
    static let shared = SessionCache()
    private var sessions: [String: TranslationSession] = [:]

    func session(_ strategy: Int32, _ src: String, _ tgt: String) -> TranslationSession {
        let key = "\(strategy)|\(src)>\(tgt)"
        if let s = sessions[key] { return s }
        let s = makeSession(Locale.Language(identifier: src), Locale.Language(identifier: tgt), strategy)
        sessions[key] = s
        return s
    }
}

/// strategy：1 lowLatency · 2 highFidelity（其他值＝系統預設）。
@available(macOS 26.0, *)
private func makeSession(_ sl: Locale.Language, _ tl: Locale.Language, _ strategy: Int32) -> TranslationSession {
    #if SUMI_SDK_STRATEGY
    if #available(macOS 26.4, *), strategy == 1 || strategy == 2 {
        return TranslationSession(installedSource: sl, target: tl,
                                  preferredStrategy: strategy == 1 ? .lowLatency : .highFidelity)
    }
    #endif
    return TranslationSession(installedSource: sl, target: tl)
}
#endif

/// Apple Translation 是否可當引擎：以 SDK ≥ 26.4 編譯且執行在 macOS ≥ 26.4（D14）。1 = 可，0 = 不可。
@_cdecl("sumi_apple_translation_supported")
public func sumi_apple_translation_supported() -> Int32 {
    #if SUMI_SDK_STRATEGY
    if #available(macOS 26.4, *) { return 1 }
    #endif
    return 0
}

/// 語言包狀態：0 installed · 1 supported（未下載）· 2 unsupported（或查詢逾時）· 3 系統太舊。
/// 同步，最多等 kSyncWaitSeconds。不可在主執行緒呼叫。
@_cdecl("sumi_apple_status")
public func sumi_apple_status(_ src: UnsafePointer<CChar>, _ tgt: UnsafePointer<CChar>) -> Int32 {
    guard #available(macOS 15.0, *) else { return 3 }
    let s = String(cString: src), t = String(cString: tgt)
    let sem = DispatchSemaphore(value: 0)
    let box = Box<Int32>(2)
    Task.detached {
        let st = await LanguageAvailability().status(
            from: Locale.Language(identifier: s), to: Locale.Language(identifier: t))
        switch st {
        case .installed: box.set(0)
        case .supported: box.set(1)
        default: box.set(2)
        }
        sem.signal()
    }
    if sem.wait(timeout: .now() + kSyncWaitSeconds) == .timedOut { return 2 }
    return box.get()
}

/// 非同步翻譯；完成時以 (ctx, code, utf8) 呼叫 cb 一次（可能在任意執行緒）。
/// strategy：1 lowLatency · 2 highFidelity。code==0 時字串為譯文，否則為錯誤代號（不含原文）。
@_cdecl("sumi_apple_translate")
public func sumi_apple_translate(
    _ src: UnsafePointer<CChar>, _ tgt: UnsafePointer<CChar>, _ text: UnsafePointer<CChar>,
    _ strategy: Int32, _ ctx: UnsafeMutableRawPointer?, _ cb: SumiTranslateCallback
) {
    let s = String(cString: src), t = String(cString: tgt), x = String(cString: text)
    #if SUMI_SDK_INSTALLED_SOURCE
    guard #available(macOS 26.0, *) else {
        reply(cb, ctx, kOSTooOld, "os_too_old")
        return
    }
    Task.detached {
        let session = await SessionCache.shared.session(strategy, s, t)
        do {
            let r = try await session.translate(x)
            reply(cb, ctx, kOK, r.targetText)
        } catch let e as TranslationError {
            if TranslationError.notInstalled ~= e {
                reply(cb, ctx, kNotInstalled, "not_installed")
            } else if TranslationError.unsupportedLanguagePairing ~= e
                        || TranslationError.unsupportedSourceLanguage ~= e
                        || TranslationError.unsupportedTargetLanguage ~= e {
                reply(cb, ctx, kUnsupported, "unsupported")
            } else {
                reply(cb, ctx, kOther, "translation_error")
            }
        } catch {
            reply(cb, ctx, kOther, "other")
        }
    }
    #else
    reply(cb, ctx, kOSTooOld, "built_without_sdk_26")
    #endif
}

// MARK: - 繁中後處理（決策 F）

private let big5 = String.Encoding(rawValue: CFStringConvertEncodingToNSStringEncoding(
    CFStringEncoding(CFStringEncodings.big5.rawValue)))

/// 是否為 Big5 常用字（A440–C67E）。次常用字區收了「确」這類簡體異體，所以不能只看編不編得出來。
private func isBig5Common(_ c: String) -> Bool {
    guard let d = c.data(using: big5), d.count == 2 else { return false }
    let code = (UInt16(d[0]) << 8) | UInt16(d[1])
    return code >= 0xA440 && code <= 0xC67E
}

/// 只轉 Big5 常用字以外的字：已是正確繁體的字（沉、采、表…）不動，簡體殘留（时、确…）才轉。
/// 全量 Hans-Hant 會把 沉→沈、采→採 等字改錯。非漢字（英數、標點）轉換後本來就不變。
/// 回傳 malloc 的字串，呼叫端以 sumi_apple_free 釋放。
@_cdecl("sumi_apple_hans_to_hant_gated")
public func sumi_apple_hans_to_hant_gated(_ text: UnsafePointer<CChar>) -> UnsafeMutablePointer<CChar>? {
    var out = ""
    for ch in String(cString: text) {
        let c = String(ch)
        out += isBig5Common(c)
            ? c
            : (c.applyingTransform(StringTransform("Hans-Hant"), reverse: false) ?? c)
    }
    return strdup(out)
}

// MARK: - 語言辨識（決策 C 的拉丁字母分支）

/// 系統語言辨識（NaturalLanguage）。信心 ≥ 0.8 才回語言碼（如 "fr"），否則回 NULL。
@_cdecl("sumi_apple_detect_language")
public func sumi_apple_detect_language(_ text: UnsafePointer<CChar>) -> UnsafeMutablePointer<CChar>? {
    let r = NLLanguageRecognizer()
    r.processString(String(cString: text))
    guard let (lang, p) = r.languageHypotheses(withMaximum: 1).first, p >= 0.8 else { return nil }
    return strdup(lang.rawValue)
}

// MARK: - 裝置端語言模型（Foundation Models）

/// 0 available · 1 Apple Intelligence 未開 · 2 裝置不支援 · 3 模型未就緒 · 4 其他 · 5 系統或 SDK 太舊
@_cdecl("sumi_fm_availability")
public func sumi_fm_availability() -> Int32 {
    #if canImport(FoundationModels)
    if #available(macOS 26.0, *) {
        switch fmModel().availability {
        case .available: return 0
        case .unavailable(.appleIntelligenceNotEnabled): return 1
        case .unavailable(.deviceNotEligible): return 2
        case .unavailable(.modelNotReady): return 3
        default: return 4
        }
    }
    #endif
    return 5
}

#if canImport(FoundationModels)
private let twTerms = "軟件→軟體、程序→程式、文件(電腦檔案)→檔案、數據→資料、網絡→網路、默認→預設、服務器→伺服器、視頻→影片、信息→訊息、用戶→使用者、質量→品質、設置→設定、菜單→選單、鏈接→連結、內存→記憶體、屏幕→螢幕、激活→啟用、支持→支援、優化→最佳化、打印→列印、項目→專案、接口→介面、登錄→登入、緩存→快取、硬盤→硬碟、在線→線上、搜索→搜尋、代碼→程式碼、函數→函式、卸載→解除安裝、配置→設定"

private func fmInstructions(_ target: String) -> String {
    let toZh = target.lowercased().hasPrefix("zh")
    let name = toZh ? "Traditional Chinese as used in Taiwan (zh-TW)" : "English"
    var s = "You are a translation engine. Translate the text the user gives you into \(name). Translate meaning, not word by word; keep idioms natural. Keep code, file paths, version numbers, product names and identifiers unchanged. Output only the translation: no explanation, no quotes, no preface."
    if toZh { s += " Use Taiwan wording and Taiwan software terminology, never Mainland China wording. Examples (Mainland→Taiwan): \(twTerms)." }
    return s
}

/// 使用者訊息的固定開頭；預熱時也用這段當 promptPrefix（issues #22）。
private let fmPromptPrefix = "Text:\n<<<\n"

private func fmPrompt(_ x: String) -> String { "\(fmPromptPrefix)\(x)\n>>>" }

/// 模型偶爾把 prompt 的分隔符一起輸出，去掉頭尾的 <<< >>>。
private func stripDelimiters(_ s: String) -> String {
    var t = s.trimmingCharacters(in: .whitespacesAndNewlines)
    if t.hasPrefix("<<<") { t = String(t.dropFirst(3)) }
    if t.hasSuffix(">>>") { t = String(t.dropLast(3)) }
    return t.trimmingCharacters(in: .whitespacesAndNewlines)
}

/// 計畫 1.10：一般用途、寬鬆內容轉換過濾（預設過濾會誤擋無害句子）。只用裝置端模型。
@available(macOS 26.0, *)
private func fmModel() -> SystemLanguageModel {
    SystemLanguageModel(useCase: .general, guardrails: .permissiveContentTransformations)
}

/// 計畫 1.10：每次新 session（翻譯不需要對話記憶），**不給任何 tools**（紅線）。
@available(macOS 26.0, *)
private func fmSession(_ target: String) -> LanguageModelSession {
    LanguageModelSession(model: fmModel(), instructions: fmInstructions(target))
}

/// 預熱好、還沒用過的 session（每個目標語言最多一個，用一次就丟）。
@available(macOS 26.0, *)
private actor FMWarm {
    static let shared = FMWarm()
    private var ready: [String: LanguageModelSession] = [:]
    func take(_ t: String) -> LanguageModelSession? { ready.removeValue(forKey: t) }
    func put(_ t: String, _ s: LanguageModelSession) { ready[t] = s }
}

@available(macOS 26.0, *)
private func fmRun(_ t: String, _ x: String, _ ctx: UnsafeMutableRawPointer?, _ cb: SumiTranslateCallback) async {
    let session = await FMWarm.shared.take(t) ?? fmSession(t)
    do {
        // 計畫 1.10：greedy、只用純文字輸出（結構化輸出即使寬鬆仍會誤擋）。
        // 用 respond、不要用 streamResponse：Glance 不搶焦點，系統視角永遠是背景程序，背景串流更容易被限速。
        // `sampling:` 在 SDK 27 標為 deprecated（改名 samplingMode:），但 SDK 26 只有舊名；為了兩邊都編得過先保留。
        let r = try await session.respond(
            to: fmPrompt(x),
            options: GenerationOptions(sampling: .greedy, maximumResponseTokens: 2000))
        reply(cb, ctx, kOK, stripDelimiters(r.content))
    } catch let e as LanguageModelSession.GenerationError {
        switch e {
        case .rateLimited: reply(cb, ctx, 6, "rate_limited")
        case .guardrailViolation, .refusal: reply(cb, ctx, 7, "guardrail")
        case .exceededContextWindowSize: reply(cb, ctx, 8, "context_exceeded")
        case .unsupportedLanguageOrLocale: reply(cb, ctx, 9, "unsupported_language")
        case .assetsUnavailable: reply(cb, ctx, 5, "model_unavailable")
        default: reply(cb, ctx, kOther, "generation_error")
        }
    } catch {
        reply(cb, ctx, kOther, "other")
    }
}
#endif

/// 非同步翻譯（裝置端模型）；回呼格式同 sumi_apple_translate。target 例："zh-TW"、"en"。
@_cdecl("sumi_fm_translate")
public func sumi_fm_translate(
    _ target: UnsafePointer<CChar>, _ text: UnsafePointer<CChar>,
    _ ctx: UnsafeMutableRawPointer?, _ cb: SumiTranslateCallback
) {
    let t = String(cString: target), x = String(cString: text)
    #if canImport(FoundationModels)
    if #available(macOS 26.0, *) {
        Task.detached { await fmRun(t, x, ctx, cb) }
        return
    }
    #endif
    reply(cb, ctx, kOSTooOld, "os_too_old")
}

/// 預熱：先建好 session 並載入模型，下一次翻譯直接用（非同步，立即返回）。
@_cdecl("sumi_fm_prewarm")
public func sumi_fm_prewarm(_ target: UnsafePointer<CChar>) {
    let t = String(cString: target)
    #if canImport(FoundationModels)
    if #available(macOS 26.0, *) {
        Task.detached {
            let s = fmSession(t)
            // 一定要帶 promptPrefix，而且要和實際送出的開頭一致（fmPrompt）。
            // 不帶前綴的 prewarm() 會讓這個 session 之後常把原文照抄或改寫成原語言（issues #22）。
            s.prewarm(promptPrefix: Prompt(fmPromptPrefix))
            await FMWarm.shared.put(t, s)
        }
    }
    #endif
}

@_cdecl("sumi_apple_free")
public func sumi_apple_free(_ p: UnsafeMutablePointer<CChar>?) {
    free(p)
}

/// 跨 Task 傳回結果用的小盒子（有鎖）。
private final class Box<T>: @unchecked Sendable {
    private var value: T
    private let lock = NSLock()
    init(_ v: T) { value = v }
    func set(_ v: T) { lock.lock(); value = v; lock.unlock() }
    func get() -> T { lock.lock(); defer { lock.unlock() }; return value }
}
