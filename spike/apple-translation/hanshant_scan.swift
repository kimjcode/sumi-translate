// 輸入：每行「字<TAB>Big5 分級」。字表產生方式：python3 逐一檢查 U+4E00–U+9FFF 能否以 cp950 編成 2 bytes，A440–C67E 為常用字（1），其餘為次常用（2）。
// 輸出：被 Hans-Hant 改動的字、改成什麼、分級。
import Foundation
let lines = try! String(contentsOfFile: CommandLine.arguments[1], encoding: .utf8).split(separator: "\n")
for l in lines {
    let p = l.split(separator: "\t"); let c = String(p[0])
    let out = c.applyingTransform(StringTransform("Hans-Hant"), reverse: false) ?? c
    if out != c { print("\(c)\t\(out)\t\(p[1])") }
}
