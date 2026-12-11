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
import Foundation
import NaturalLanguage
import Translation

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

@_cdecl("sumi_apple_free")
public func sumi_apple_free(_ p: UnsafeMutablePointer<CChar>?) {
    free(p)
}
