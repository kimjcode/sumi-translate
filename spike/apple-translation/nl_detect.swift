// 只輸出段號與判斷結果，不輸出樣本內容。
import Foundation
import NaturalLanguage

let path = CommandLine.arguments[1]
let raw = try! String(contentsOfFile: path, encoding: .utf8)
var segs: [String] = [""]
for line in raw.components(separatedBy: "\n") {
    if line == "---" { segs.append("") } else { segs[segs.count - 1] += line + "\n" }
}
segs = segs.map { $0.trimmingCharacters(in: .whitespacesAndNewlines) }.filter { !$0.isEmpty }

func fmt(_ h: [NLLanguage: Double]) -> String {
    h.sorted { $0.value > $1.value }.prefix(2).map { "\($0.key.rawValue)(\(String(format: "%.2f", $0.value)))" }.joined(separator: " ")
}
for (i, s) in segs.enumerated() {
    let r = NLLanguageRecognizer()
    r.processString(s)
    let free = r.dominantLanguage?.rawValue ?? "nil"
    let freeH = fmt(r.languageHypotheses(withMaximum: 2))
    let c = NLLanguageRecognizer()
    c.languageConstraints = [.english, .simplifiedChinese, .traditionalChinese]
    c.processString(s)
    let con = c.dominantLanguage?.rawValue ?? "nil"
    let conH = fmt(c.languageHypotheses(withMaximum: 2))
    let nonWS = s.unicodeScalars.filter { !CharacterSet.whitespacesAndNewlines.contains($0) }
    let cjk = nonWS.filter { (0x4E00...0x9FFF).contains($0.value) || (0x3400...0x4DBF).contains($0.value) }.count
    let ratio = Double(cjk) / Double(max(nonWS.count, 1))
    print("\(i + 1)\t\(nonWS.count)\t\(free)\t\(freeH)\t\(con)\t\(conH)\t\(String(format: "%.2f", ratio))")
}
