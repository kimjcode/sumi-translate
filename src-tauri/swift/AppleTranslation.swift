// Spike（spike/apple-translation）：Apple Translation framework 的 C ABI 橋接。
// 由 build.rs 以 swiftc 編成 static lib 連進 sumi_lib；Rust 端見 src/spike_apple.rs。
// 不開任何視窗：用 macOS 26 的 TranslationSession(installedSource:target:)。
// 紅線：此檔不寫任何 log（不可含剪貼簿內容）。
//
// 編譯條件（build.rs 依 SDK 版本定義）：
//   SUMI_SDK_INSTALLED_SOURCE：SDK ≥ 26.0。沒有的話翻譯一律回 os_too_old。
//   SUMI_SDK_STRATEGY：SDK ≥ 26.4。
// TranslationSession.Strategy 是 @available(macOS 26.4)：SDK < 26.4 根本沒有這個型別（編譯期門檻），
// 執行期也要 macOS ≥ 26.4（執行期門檻）。沒定義時策略切換降級為「一律系統預設」。
import AppKit
import Foundation
import NaturalLanguage
import Translation
#if canImport(FoundationModels)
import FoundationModels
#endif

public typealias SumiTranslateCallback = @convention(c) (
    UnsafeMutableRawPointer?, Int32, UnsafePointer<CChar>?
) -> Void

// 狀態碼（與 Rust 端一致）
// 0 ok · 1 not_installed · 2 unsupported · 3 os_too_old · 4 other_error
private let kOK: Int32 = 0
private let kNotInstalled: Int32 = 1
private let kUnsupported: Int32 = 2
private let kOSTooOld: Int32 = 3
private let kOther: Int32 = 4

#if SUMI_SDK_INSTALLED_SOURCE
@available(macOS 26.0, *)
private actor SessionCache {
    static let shared = SessionCache()
    /// key 含策略，切換策略不會丟掉另一個策略的 session（量閒置延遲時兩種都要保留）。
    private var sessions: [String: TranslationSession] = [:]
    /// 0 系統預設 · 1 lowLatency · 2 highFidelity
    var strategy: Int32 = 0

    func session(_ src: String, _ tgt: String) -> TranslationSession {
        let key = "\(strategy)|\(src)>\(tgt)"
        if let s = sessions[key] { return s }
        let s = makeSession(Locale.Language(identifier: src), Locale.Language(identifier: tgt), strategy)
        sessions[key] = s
        return s
    }

    func reset() { sessions.removeAll() }
    func setStrategy(_ v: Int32) { strategy = v }
}

@available(macOS 26.0, *)
private func makeSession(_ sl: Locale.Language, _ tl: Locale.Language, _ strategy: Int32) -> TranslationSession {
    #if SUMI_SDK_STRATEGY
    if #available(macOS 26.4, *), strategy != 0 {
        return TranslationSession(installedSource: sl, target: tl,
                                  preferredStrategy: strategy == 1 ? .lowLatency : .highFidelity)
    }
    #endif
    return TranslationSession(installedSource: sl, target: tl)
}
#endif

private func reply(_ cb: SumiTranslateCallback, _ ctx: UnsafeMutableRawPointer?, _ code: Int32, _ s: String) {
    s.withCString { cb(ctx, code, $0) }
}

/// 策略切換是否真的生效：1 = 以 SDK ≥ 26.4 編譯且執行在 macOS ≥ 26.4；0 = 降級（一律系統預設）。
@_cdecl("sumi_apple_strategy_supported")
public func sumi_apple_strategy_supported() -> Int32 {
    #if SUMI_SDK_STRATEGY
    if #available(macOS 26.4, *) { return 1 }
    #endif
    return 0
}

/// 語言包狀態：0 installed · 1 supported（未下載）· 2 unsupported · 3 OS < 15。同步（內部等待）。
@_cdecl("sumi_apple_status")
public func sumi_apple_status(_ src: UnsafePointer<CChar>, _ tgt: UnsafePointer<CChar>) -> Int32 {
    guard #available(macOS 15.0, *) else { return 3 }
    let s = String(cString: src), t = String(cString: tgt)
    let sem = DispatchSemaphore(value: 0)
    var out: Int32 = 2
    Task.detached {
        let st = await LanguageAvailability().status(
            from: Locale.Language(identifier: s), to: Locale.Language(identifier: t))
        switch st {
        case .installed: out = 0
        case .supported: out = 1
        default: out = 2
        }
        sem.signal()
    }
    sem.wait()
    return out
}

/// 非同步翻譯；完成時以 (ctx, code, utf8) 呼叫 cb（cb 可能在任意執行緒）。
/// code==0 時字串為譯文，否則為錯誤描述（不含原文）。
@_cdecl("sumi_apple_translate")
public func sumi_apple_translate(
    _ src: UnsafePointer<CChar>, _ tgt: UnsafePointer<CChar>, _ text: UnsafePointer<CChar>,
    _ ctx: UnsafeMutableRawPointer?, _ cb: SumiTranslateCallback
) {
    let s = String(cString: src), t = String(cString: tgt), x = String(cString: text)
    #if SUMI_SDK_INSTALLED_SOURCE
    guard #available(macOS 26.0, *) else {
        reply(cb, ctx, kOSTooOld, "requires macOS 26")
        return
    }
    Task.detached {
        let session = await SessionCache.shared.session(s, t)
        do {
            let r = try await session.translate(x)
            reply(cb, ctx, kOK, r.targetText)
        } catch let e as TranslationError {
            if TranslationError.notInstalled ~= e {
                reply(cb, ctx, kNotInstalled, "notInstalled")
            } else if TranslationError.unsupportedLanguagePairing ~= e
                        || TranslationError.unsupportedSourceLanguage ~= e
                        || TranslationError.unsupportedTargetLanguage ~= e {
                reply(cb, ctx, kUnsupported, e.errorDescription ?? "unsupported")
            } else {
                reply(cb, ctx, kOther, e.errorDescription ?? "TranslationError")
            }
        } catch {
            reply(cb, ctx, kOther, "\(type(of: error))")
        }
    }
    #else
    reply(cb, ctx, kOSTooOld, "built with SDK < 26.0")
    #endif
}

/// 丟掉所有快取的 session（量冷啟動用）。
@_cdecl("sumi_apple_reset")
public func sumi_apple_reset() {
    #if SUMI_SDK_INSTALLED_SOURCE
    guard #available(macOS 26.0, *) else { return }
    let sem = DispatchSemaphore(value: 0)
    Task.detached { await SessionCache.shared.reset(); sem.signal() }
    sem.wait()
    #endif
}

/// 設定之後建立的 session 用哪個策略（0 預設 · 1 lowLatency · 2 highFidelity）。
/// 降級建置（SDK < 26.4）或執行在 macOS < 26.4 時，值會被記下但不生效。
@_cdecl("sumi_apple_set_strategy")
public func sumi_apple_set_strategy(_ v: Int32) {
    #if SUMI_SDK_INSTALLED_SOURCE
    guard #available(macOS 26.0, *) else { return }
    let sem = DispatchSemaphore(value: 0)
    Task.detached { await SessionCache.shared.setStrategy(v); sem.signal() }
    sem.wait()
    #endif
}

/// 簡→繁後處理：Foundation `applyingTransform(StringTransform("Hans-Hant"))`（ICU 字元層級轉換）。
/// 回傳 malloc 的字串，呼叫端須以 sumi_apple_free 釋放。
@_cdecl("sumi_apple_hans_to_hant")
public func sumi_apple_hans_to_hant(_ text: UnsafePointer<CChar>) -> UnsafeMutablePointer<CChar>? {
    let s = String(cString: text)
    let out = s.applyingTransform(StringTransform("Hans-Hant"), reverse: false) ?? s
    return strdup(out)
}

private let big5 = String.Encoding(rawValue: CFStringConvertEncodingToNSStringEncoding(
    CFStringEncoding(CFStringEncodings.big5.rawValue)))

/// 只轉「Big5 編不出來」的字（決策 F 草案）：已是正確繁體的字（沉、采、表…）不動，
/// 簡體殘留（时、确…）才轉。避免整句 Hans-Hant 把「手表示」改成「手錶示」這類錯。
@_cdecl("sumi_apple_hans_to_hant_gated")
public func sumi_apple_hans_to_hant_gated(_ text: UnsafePointer<CChar>) -> UnsafeMutablePointer<CChar>? {
    var out = ""
    for ch in String(cString: text) {
        let c = String(ch)
        out += c.canBeConverted(to: big5) ? c : (c.applyingTransform(StringTransform("Hans-Hant"), reverse: false) ?? c)
    }
    return strdup(out)
}

/// 系統語言辨識（NaturalLanguage）。信心 ≥ 0.8 才回語言碼（如 "fr"），否則回 NULL。
@_cdecl("sumi_apple_detect_language")
public func sumi_apple_detect_language(_ text: UnsafePointer<CChar>) -> UnsafeMutablePointer<CChar>? {
    let r = NLLanguageRecognizer()
    r.processString(String(cString: text))
    guard let (lang, p) = r.languageHypotheses(withMaximum: 1).first, p >= 0.8 else { return nil }
    return strdup(lang.rawValue)
}

// MARK: - 體感實驗：Apple 裝置端語言模型（Foundation Models）
// 每次翻譯開一個新 session（翻譯不需要對話記憶），greedy 取樣、寬鬆安全過濾
// （permissiveContentTransformations：預設過濾會誤擋無害句子，見 private/research-apple-fm.md）。
// 狀態碼沿用上面 0–4，另加：5 model_unavailable · 6 rate_limited · 7 guardrail · 8 context_exceeded · 9 unsupported_language

/// 0 available · 1 Apple Intelligence 未開 · 2 裝置不支援 · 3 模型未就緒 · 4 其他 · 5 系統或 SDK 太舊
@_cdecl("sumi_fm_availability")
public func sumi_fm_availability() -> Int32 {
    #if canImport(FoundationModels)
    if #available(macOS 26.0, *) {
        switch SystemLanguageModel.default.availability {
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

/// 本 App 此刻是否在前景（NSRunningApplication.isActive）。量背景限速用。
@_cdecl("sumi_app_is_active")
public func sumi_app_is_active() -> Int32 {
    NSRunningApplication.current.isActive ? 1 : 0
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

/// 模型偶爾把 prompt 的分隔符一起輸出（研究實測 10/40），去掉頭尾的 <<< >>>。
private func stripDelimiters(_ s: String) -> String {
    var t = s.trimmingCharacters(in: .whitespacesAndNewlines)
    if t.hasPrefix("<<<") { t = String(t.dropFirst(3)) }
    if t.hasSuffix(">>>") { t = String(t.dropLast(3)) }
    return t.trimmingCharacters(in: .whitespacesAndNewlines)
}
#endif

public typealias SumiPartialCallback = @convention(c) (UnsafeMutableRawPointer?, UnsafePointer<CChar>?) -> Void

#if canImport(FoundationModels)
@available(macOS 26.0, *)
private func fmModel() -> SystemLanguageModel {
    SystemLanguageModel(useCase: .general, guardrails: .permissiveContentTransformations)
}

/// 預熱好、還沒用過的 session（每個目標語言最多一個，用一次就丟）。
@available(macOS 26.0, *)
private actor FMWarm {
    static let shared = FMWarm()
    private var ready: [String: LanguageModelSession] = [:]
    func take(_ t: String) -> LanguageModelSession? { ready.removeValue(forKey: t) }
    func put(_ t: String, _ s: LanguageModelSession) { ready[t] = s }
    func clear() { ready.removeAll() }
}

/// 使用者訊息的固定開頭；預熱時也用這段當 promptPrefix。
private let fmPromptPrefix = "Text:\n<<<\n"

/// 送給模型的使用者訊息。style 0：只有分隔符包住的原文（目前做法）；
/// style 1：每次都寫明「把下面這段〈來源語言〉翻成〈目標語言〉」，並說明可能是殘缺片段、不要續寫或改寫。
private func fmPrompt(_ t: String, _ source: String?, _ x: String, _ style: Int32) -> String {
    guard style == 1 else { return "\(fmPromptPrefix)\(x)\n>>>" }
    let en = Locale(identifier: "en")
    let src = source.flatMap { en.localizedString(forLanguageCode: $0) } ?? "the source language"
    let tgt = t.lowercased().hasPrefix("zh") ? "Traditional Chinese as used in Taiwan" : "English"
    return "Translate the following \(src) text into \(tgt). It may be an incomplete fragment copied from a longer text: translate exactly what is there, do not continue, complete or rewrite it in \(src).\n<<<\n\(x)\n>>>"
}

@available(macOS 26.0, *)
private func fmRun(_ t: String, _ x: String, _ ctx: UnsafeMutableRawPointer?,
                   _ partial: SumiPartialCallback?, _ cb: SumiTranslateCallback,
                   source: String? = nil, style: Int32 = 0, useWarm: Bool = true) async {
    let warm = useWarm ? await FMWarm.shared.take(t) : nil
    let session = warm ?? LanguageModelSession(model: fmModel(), instructions: fmInstructions(t))
    do {
        let stream = session.streamResponse(
            to: fmPrompt(t, source, x, style),
            options: GenerationOptions(sampling: .greedy, maximumResponseTokens: 2000))
        var last = ""
        for try await snap in stream {
            last = snap.content
            if let partial {
                let p = stripDelimiters(last)
                if !p.isEmpty { p.withCString { partial(ctx, $0) } }
            }
        }
        reply(cb, ctx, kOK, stripDelimiters(last))
    } catch let e as LanguageModelSession.GenerationError {
        switch e {
        case .rateLimited: reply(cb, ctx, 6, "rate_limited")
        case .guardrailViolation: reply(cb, ctx, 7, "guardrail")
        case .refusal: reply(cb, ctx, 7, "refusal")
        case .exceededContextWindowSize: reply(cb, ctx, 8, "context_exceeded")
        case .unsupportedLanguageOrLocale: reply(cb, ctx, 9, "unsupported_language")
        case .assetsUnavailable: reply(cb, ctx, 5, "assets_unavailable")
        default: reply(cb, ctx, kOther, "generation_error")
        }
    } catch {
        reply(cb, ctx, kOther, "\(type(of: error))")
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
        Task.detached { await fmRun(t, x, ctx, nil, cb) }
        return
    }
    #endif
    reply(cb, ctx, kOSTooOld, "requires macOS 26 and SDK with FoundationModels")
}

/// 串流版：每收到一段就以 (ctx, 目前為止的全文) 呼叫 partial，最後照常呼叫 cb。
/// partial 一定在 cb 之前、同一個 Task 依序呼叫。
@_cdecl("sumi_fm_translate_stream")
public func sumi_fm_translate_stream(
    _ target: UnsafePointer<CChar>, _ text: UnsafePointer<CChar>,
    _ ctx: UnsafeMutableRawPointer?, _ partial: SumiPartialCallback, _ cb: SumiTranslateCallback
) {
    let t = String(cString: target), x = String(cString: text)
    #if canImport(FoundationModels)
    if #available(macOS 26.0, *) {
        Task.detached { await fmRun(t, x, ctx, partial, cb) }
        return
    }
    #endif
    reply(cb, ctx, kOSTooOld, "requires macOS 26 and SDK with FoundationModels")
}

/// 根因探測用：可指定來源語言、提示寫法、是否使用預熱好的 session。
@_cdecl("sumi_fm_translate_ex")
public func sumi_fm_translate_ex(
    _ target: UnsafePointer<CChar>, _ source: UnsafePointer<CChar>, _ text: UnsafePointer<CChar>,
    _ style: Int32, _ useWarm: Int32,
    _ ctx: UnsafeMutableRawPointer?, _ cb: SumiTranslateCallback
) {
    let t = String(cString: target), src = String(cString: source), x = String(cString: text)
    #if canImport(FoundationModels)
    if #available(macOS 26.0, *) {
        Task.detached {
            await fmRun(t, x, ctx, nil, cb, source: src.isEmpty ? nil : src, style: style, useWarm: useWarm != 0)
        }
        return
    }
    #endif
    reply(cb, ctx, kOSTooOld, "requires macOS 26 and SDK with FoundationModels")
}

/// 丟掉所有預熱好的 session（根因探測的「不預熱」組用）。同步。
@_cdecl("sumi_fm_clear_warm")
public func sumi_fm_clear_warm() {
    #if canImport(FoundationModels)
    if #available(macOS 26.0, *) {
        let sem = DispatchSemaphore(value: 0)
        Task.detached { await FMWarm.shared.clear(); sem.signal() }
        sem.wait()
    }
    #endif
}

/// 預熱：先建好 session 並載入模型，下一次翻譯直接用（非同步，立即返回）。
@_cdecl("sumi_fm_prewarm")
public func sumi_fm_prewarm(_ target: UnsafePointer<CChar>) {
    let t = String(cString: target)
    #if canImport(FoundationModels)
    if #available(macOS 26.0, *) {
        Task.detached {
            let s = LanguageModelSession(model: fmModel(), instructions: fmInstructions(t))
            // 一定要帶 promptPrefix，而且要和實際送出的開頭一致（fmPrompt style 0）。
            // 不帶前綴的 prewarm() 會讓這個 session 之後常把原文照抄或改寫成原語言（issues #22，已實測重現）。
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
