// Spike 探針：不開任何視窗，直接用 Translation framework（macOS 26+ 的 installedSource init）。
// 用法：swiftc -O probe.swift -o probe && ./probe status | ./probe translate <src> <tgt> "<text>"
import Foundation
import Translation

func lang(_ s: String) -> Locale.Language { Locale.Language(identifier: s) }

@main struct Probe {
    static func main() async {
        let a = CommandLine.arguments
        guard a.count >= 2 else { print("usage: status | translate src tgt text | session src tgt"); exit(2) }
        switch a[1] {
        case "status":
            let av = LanguageAvailability()
            let pairs = [("en","zh-Hant"),("zh-Hant","en"),("en","zh-Hans"),("en","ja"),("en","ko"),("en","de"),("en","pt-BR")]
            for (s,t) in pairs {
                let st = await av.status(from: lang(s), to: lang(t))
                print("\(s)->\(t): \(st)")
            }
            print("supported count:", await av.supportedLanguages.count)
        case "session":
            let s = TranslationSession(installedSource: lang(a[2]), target: lang(a[3]))
            print("canRequestDownloads=\(s.canRequestDownloads) isReady=\(await s.isReady)")
            do { try await s.prepareTranslation(); print("prepareTranslation: ok") }
            catch { print("prepareTranslation error: \(error) | \(String(describing: (error as? LocalizedError)?.errorDescription))") }
        case "translate":
            let t0 = Date()
            let s = TranslationSession(installedSource: lang(a[2]), target: lang(a[3]))
            do {
                let r = try await s.translate(a[4])
                let t1 = Date()
                let r2 = try await s.translate(a[4])
                let t2 = Date()
                print("first=\(Int(t1.timeIntervalSince(t0)*1000))ms second=\(Int(t2.timeIntervalSince(t1)*1000))ms")
                print(r.targetText); _ = r2
            } catch {
                print("translate error after \(Int(Date().timeIntervalSince(t0)*1000))ms: \(error) | \(String(describing: (error as? LocalizedError)?.errorDescription))")
            }
        default: exit(2)
        }
    }
}
