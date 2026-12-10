import Foundation
let big5 = String.Encoding(rawValue: CFStringConvertEncodingToNSStringEncoding(CFStringEncoding(CFStringEncodings.big5.rawValue)))
func gated(_ s: String) -> String {
    var out = ""
    for ch in s {
        let c = String(ch)
        if c.canBeConverted(to: big5) { out += c }
        else { out += c.applyingTransform(StringTransform("Hans-Hant"), reverse: false) ?? c }
    }
    return out
}
func plain(_ s: String) -> String { s.applyingTransform(StringTransform("Hans-Hant"), reverse: false) ?? s }
let tests = ["健康檢查在30秒後超时。", "这个后台系统的发布", "沉浸式體驗、宿舍、風采、征服、彷彿、茶几、挽回、干擾、皇后、范先生",
             "请确认设置页面的信息", "連線逾時，請重試。"]
for t in tests { print("原文：\(t)\n  全量：\(plain(t))\n  只轉非Big5：\(gated(t))") }
