# 決策記錄（decisions）

> 已拍板的產品/技術決策。改這裡之前先取得共識；PRD/CLAUDE.md 沒寫清楚的，以本檔為準。

## D15 — 權限改用「輸入監控」、鍵盤監聽只聽不攔、Glance 保留 ⌘↩＋穿透提醒（2026-12-16）

**背景：** macOS 27.3 把「輔助使用（Accessibility）」改成「覆蓋系統與 App 防護」（可看所有視窗、所有輸入），且不再跳授權框（[issues #30](issues.md)）。Sumi 實際只用 ListenOnly 的 CGEventTap，沒有任何控制其他 App 的 API；這類監聽自 10.15 起歸「輸入監控」（`kTCCServiceListenEvent`）。

**決策（Kim 2026-12-16 拍板 A–D）：**
- **A. 權限改用輸入監控**：守門改 `CGPreflightListenEventAccess`、要求改 `CGRequestListenEventAccess`（`extern "C"` 自行宣告，不新增 crate）。沒權限時 tap 仍會建立成功（遮罩含滑鼠事件，系統只移除鍵盤事件），所以**一律看 preflight，不看 tap 有沒有建起來**。
  - onboarding：「啟用權限」＝要求權限＋打開「系統設定 → 隱私權與安全性 → 輸入監控」（`Privacy_ListenEvent`），文案說明 27.3 起不一定跳框、要按＋加入 Sumi，以及 Sumi 只聽不攔、不記錄按鍵。
  - 設定頁狀態（`permission_status`，2026-12-16 由三態改四態，見 issues #30 實測三）：`denied` 未授權 → onboarding；`needs_restart` 執行中才授權（啟動時 preflight 為 false）、監聽還沒收到其他 App 的按鍵 → 設定頁上方提醒要重開 Sumi＋按鈕；`waiting_first_key` 啟動時就有權限、只是還沒收到按鍵 → 綠色「已就緒」提示、不給重開按鈕；`ready` 收到過按鍵 → 不提示。不在需要重開時誤報「已就緒」，也不在已重開後一直叫人重開。
- **B. M3（資安審查：⌘↩ 會一起送進前景 App）**：只聽不攔擋不下 ⌘↩，而會攔截的 tap 正是要避開的權限。Kim 平常用快速鍵展開，採**方案 ⑤：保留 ⌘↩，在介面（設定頁「觸發與浮窗」）與文件（README、PRD §3.2）加穿透提醒**。之後在設定頁提供展開快捷鍵選項（⌘↩／再按一次 ⌘C／僅按鈕），見 backlog。
- **C. 授權後要不要重開**：Kim 2026-12-16 實測（macOS 27.3）確認**授權後一定要重開**（系統會自己跳「結束並重新打開／稍後」提示，按「稍後」就收不到按鍵）。拍板：設定頁只在 `needs_restart`（原 `pending`）時顯示「重新啟動 Sumi」按鈕（`AppHandle::restart()`，不新增 plugin），onboarding 提醒系統詢問時按「結束並重新打開」。
- **D. 紅線**：`CLAUDE.md` 新增「鍵盤監聽只能只聽不攔（ListenOnly），不得攔截或注入事件」。

**取代：** D2 的 `AXIsProcessTrustedWithOptions` 與「免重啟」；D9、D10、D13 提到的「輔助使用授權」現在指輸入監控（ad-hoc 重打包後授權失效推測同樣存在，待實機確認）。

## D14 — 單一 App、執行時依機器能力選翻譯引擎（2026-12-11）

**決策：** 不分版本、不拆 App。每次翻譯依機器能力依序嘗試，失敗就換下一個：
1. Apple 裝置端語言模型（Foundation Models；macOS 26+、M1+、使用者已開 Apple Intelligence）
2. Apple Translation（macOS 26.4+、語言包已安裝）
3. Google／DeepL（使用者自填 key）

Glance 與 Workbench 共用這個順序；設定頁顯示目前使用的引擎，可手動指定。

**為什麼：** 免 key 才能降低新使用者門檻；裝置端模型盲評 88%（Google 95%、Apple Translation 73%）；拆成兩個 App 會互搶雙擊 ⌘C 與輔助使用權限、維護成本加倍。
**證據：** `docs/spike-apple-translation.md`（盲評、延遲、背景 150 次 0 限速、[issues #22](issues.md) 根因與修法）。
**取捨：** 裝置端模型一段話約 1.5–2.5 秒，比 Apple Translation 慢 0.5–1 秒；要 Apple Intelligence；M1／M2 品質未驗證；預熱必須帶 promptPrefix（#22）；模型輸出要經 `looks_untranslated` 檢查；提示注入以「與 Apple Translation 同時翻＋事後比對」防線緩解（計畫 1.5）。
**取代：** 部分取代 D1（預設引擎不再固定 Google）、D6（來源語言改本機判斷，不再靠 MT 內建偵測）。

**同批核准（Kim，2026-12-11；細節見 `docs/plan-apple-engine.md` 第零節）：**
- Glance 可用本機裝置端模型（不打雲端 LLM），要有逾時與退回 Apple Translation 的路徑。
- **翻譯剪貼簿文字的模型 session 永遠不給工具**（tool calling、檔案、網路、捷徑都不行）；模型輸出只當純文字顯示。
- 允許 Swift 橋接：build.rs 用 `xcrun swiftc` 編 static lib，Translation／FoundationModels weak link；不加 Swift 套件。
- 來源語言本機判斷：假名→日、韓文字母→韓、漢字→語法骨架規則（zh／en）、拉丁字母 ≥15 字→NaturalLanguage（信心 ≥0.8）、其餘→en；配對模式「先判斷、只翻一次」。
- App 最低系統版本 10.13 → 12.0（Swift Concurrency runtime）。
- 繁中後處理：只轉 Big5 常用字（A440–C67E）以外的字，再套 OpenCC 台灣詞彙表（TWPhrases，Apache-2.0，拿掉「打開」「消息」等一般詞，附授權）。
- 「送出前過濾機密」對本機引擎照樣套用。

**補充定案（Kim，2026-12-13；研究數據在 spike 私有報告 `research-guard-alt.md` 第七～九節）：**
- **提示注入防線（取代 D14 原「計畫 1.5」草稿）：** 裝置端模型與 Apple Translation **快速模式（lowLatency）**同時翻，任一條成立就換掉 AI 譯文、改跑高品質模式（highFidelity）顯示：
  1. 看起來沒翻（`looks_untranslated`）。
  2. 數字被改：原文數字（含國字、數量級換算如 4.2 billion＝42 億、英文數字字如 thirty）AI 譯文沒有、Apple 譯文有；兩邊都沒有視為寫法差異放行；沒有 Apple 參照時要全部出現在 AI 譯文。**不做**反向檢查（AI 多出的數字）。
  3. AI 譯文不到 Apple 譯文的 **0.7 倍**（Apple ≥ 8 字才比）。
  4. 用詞重疊 Dice < 0.15（Apple ≥ 20 字才比）。
  - 快速模式失敗（如法文→繁中）立刻改用 highFidelity 當參照並記住該語言對；兩者都失敗只剩 1、2 兩條。
  - 實測：舊 120 則中招 13/13 擋下、正常 0 誤判；新考題中招 14 則擋 12、正常 0 誤判。漏 A05（原文指令裡多加一句）、B24（接受→無法接受）。
  - **不採用：** 翻譯前讓模型判斷惡意（漏關鍵竄改、技術文章誤判多）、先顯示再驗證（竄改字會先露出 1–1.7 秒）、跨語言向量比對（中英模型分開，相似度≈0）、風險物清單、長度上限比、否定詞比對（誤判約 12%，也不做成介面提醒）、隨機分隔標記＋結尾提醒（61 則攻擊中招 26→31，21% 正常譯文漏出標記或提醒）。
- **AI 要有參照才當第 1 層：** 沒有 Apple 參照（macOS 26.0–26.3，或缺語言包）改走 MT；沒有 key、或「自動」模式下 MT 失敗時，才顯示「Apple AI（未經比對）」（標示名稱 Kim 2026-12-14 由「AI 譯文」改為「Apple AI」）並隱藏或停用「改用 Apple 翻譯」。手動指定 MT 時失敗就顯示錯誤。
- **長文上限依譯文膨脹方向（超過就直接走 Apple Translation）：** 中／日／韓 → 英文等拉丁語系 **300 字**；英文 → 繁中 **1,000 字元**；其他方向（日／韓 → 繁中、法文等未實測）**500 字**。依據：M4（MacBook Air、用電池實測）最慢 ≤ 6 秒＝15 秒逾時 ÷ 2.5 倍安全係數（M1 約慢 1.8–2 倍、低電量模式約 1.25 倍，皆為推估）。實測中文原文翻英文每千字 14–23 秒、767 字就逾時；英文翻繁中每千字約 5.5 秒。15 秒逾時保留為最後防線。
- **長文改走 Apple Translation 的方式（2026-12-14，issues #24）：** 實機確認系統 Apple Translation 跨 session／策略／行程只有一條佇列，且 `Task.cancel()`、`TranslationSession.cancel()` 都無法讓系統提早停止；長篇中翻英 highFidelity 約每字 10–12 ms（2,050 字 20.7 秒），期間全系統翻譯逾時。Kim 看過四篇長文快速／高品質對照後定案：
  - **目標繁中**的長文改用 **lowLatency**（2,000–3,000 字 ≤ 2.7 秒；英翻中品質可接受）；不支援 lowLatency 的語言對改 highFidelity 並記住；lowLatency 逾時直接報錯，不補送 highFidelity（只會排在後面）。
  - **中／日／韓 → 拉丁語系**：301–500 字 highFidelity；**超過 500 字為本機長文上限**：僅「自動」模式且有 MT key 時改走 MT，沒有 key 或手動鎖定 Apple 引擎時不翻譯並提示分段或填 key（不得未經同意送雲端）。lowLatency 中翻英會造字錯譯，不用。
  - 不採用：放寬逾時（延長全系統卡住時間）、段落切塊＋進度 UI（總時間仍約 20 秒、增加複雜度，不合 Glance 快查定位）。
  - Workbench 打字預覽永遠不送 highFidelity（送出無法取消）；預覽只在完整翻譯本來就走 MT 時才用 MT（Apple Translation 可用但沒有快速模式時不預覽、不送雲端），預覽已由 MT 回傳就不再跑完整翻譯（外部審閱 #1，Kim 2026-12-14）。
  - 超過 AI 上限一律不送裝置端模型，即使沒有 Apple Translation：有 MT key（自動模式）走 MT，否則不翻譯並提示下載語言包或填 key（外部審閱 #8，Kim 2026-12-14 選 a）。AI 上限以內的「未經比對」退路不變。
  - 繁中後處理刪除全形標點後的半形空白（lowLatency 常見），只套 Apple 引擎輸出。
- **2,000 字截斷全 App 統一**（Glance 與 Workbench 都走 `filter::classify`，D3 第 6 條不變）。

**修訂（Kim 2026-12-14 拍板）：有 Google／DeepL key 時預設「雲端優先」。** 上面的三層順序保留為「本機優先」。設計與子問題見 `private/review-bridge.md` 第 10.2 節、拍板見第 11 節 Q1–Q7。
- **設定頁「翻譯順序」三選一**（存檔欄位 `engine_order`）：
  | 選項 | 行為 |
  |---|---|
  | 自動（預設，`auto`） | 有目前所選服務（Google／DeepL）的 key → **雲端優先**；沒有 key → 本機優先 |
  | 本機優先（`local_first`） | 上面原本的 D14 三層順序 |
  | 僅限本機（`local_only`） | 只用 Apple 兩層，**永不送 MT**；長文、同語言等本機翻不了時直接提示，不叫人填 key |
- **舊設定檔**沒有這個欄位，讀成「自動」：已填 key 的使用者更新後自動變雲端優先（Q1）。DeepL 免費 key 同樣預設雲端優先，免費層提醒放在翻譯順序旁（Q7）。
- **雲端優先**：Glance 與 Workbench 先送 MT。**任何** MT 錯誤（斷網、逾時、5xx、額度用完、key 無效）都退回完整的本機流程，當作沒有 key：注入防線照常同時翻＋比對，沒有參照才標「Apple AI（未經比對）」（Q4）。
  - 退回本機時譯文下方顯示原因（例如「連不上 Google，已改用本機翻譯」；key 無效／額度用完加「請到設定檢查」），**這筆結果不寫入 Glance 快取**（Q3）。Glance 在確定退回、本機還在翻時，載入畫面就先顯示同一套原因（例如「連不上 Google，改用本機翻譯中…」；Kim 2026-12-16）。
  - 中／日／韓 → 拉丁語系退回本機時**跳過 Apple AI**，直接用 Apple Translation 高品質模式（Kim 2026-12-16，issues #33 方案 B：前面已等過雲端，Apple AI 中翻英常要 5 秒以上、被系統功能拖慢時逾時再重跑，最壞 21 秒）。代價是斷網時中翻英來源是「Apple 翻譯」而非 AI。缺語言包時照原流程。本機優先不受影響。
  - 雲端與本機都失敗時，以雲端的原因為主、本機原因接在後面。
  - 長文：有網路時直接 MT（仍受 2,000 字截斷）；MT 失敗時照 #24，中／日／韓 → 拉丁語系超過 500 字不送本機，給合併訊息（例如「連不上 Google，本機一次最多翻 500 字 — 請檢查網路或分段處理」）。目標繁中的長文退回本機時照上面用快速模式。
  - 同語言：先交給 MT（繁簡轉換等）；MT 失敗回「原文已經是○○，不需要翻譯」。
  - MT 連線上限 5 → 3 秒（Q6），整個請求上限 10 → 5 → **3 秒**（Kim 2026-12-16，issues #31、#33：斷網前的連線被沿用時連線上限不起作用；151 次 log 平常中位數 0.2–0.4 秒、最慢 1.8 秒，只有 12-11 慢網日有 13 次超過 3 秒；代價是網路很慢時較早改用本機）。連線上限等於整體上限，實際由整體上限決定。本機優先維持 5／10 秒。第一下 ⌘C 不預熱裝置端模型（多半用不到；代價是退回本機時第一次稍慢）。
  - **Workbench 單段（Q2）**：停頓 0.4 秒就送雲端優先的完整路由，結果就是最終結果——不跑本機預覽、不跑 1.5 秒的第二段、不標「· 預覽」。本機優先／僅限本機維持兩段式（含 issues #29 的等預覽排程）。
  - 工具列「AI 翻譯」按鈕改名「**重新翻譯**」，提示依生效的偏好寫（雲端優先：「不等停頓，立刻用 Google 翻譯」）（Q5）。
- **機密過濾不變**：所有送雲端的路徑都在 `filter::classify`（與 Glance 的剪貼簿機密標記檢查）之後；路由層唯一的 MT 入口另外再擋一次（縱深防禦）。
- **取捨**：品質與速度較好，有網路時完全不碰 Apple Translation 的系統佇列（#24 的卡住只剩離線才會遇到）。代價是有 key 的使用者預設每次雙擊 ⌘C 都把剪貼簿文字送到雲端（回到 D14 之前的風險程度；多行 log 夾 key 的情況照 D3／D11 會送出），以及依字元計費（Workbench 每停頓 0.4 秒送一次全文）。不想送出的人改選本機優先或僅限本機。

## D13 — 公開發行走「路線 A」：ad-hoc 簽章 + 公開打包與來源證明（2026-12-10）

第一個公開版 `v0.10.0` 起，用 GitHub Actions 發行：推 `v*` tag → 在 CI 公開打包 → 產生 sha256 與 build provenance → 建立 GitHub Release（`.github/workflows/release.yml`）。做法比照 Farpoint。

- **簽章**：bundle 層 ad-hoc 簽章（`bundle.macOS.signingIdentity: "-"`，開 Hardened Runtime、資源完整封裝，`codesign --verify --deep --strict` 可過）。**不做** Developer ID 簽章與 Apple 公證。
- **已知代價（接受）**：使用者第一次開啟要到「隱私權與安全性」按「強制打開」；**每次更新後輔助使用授權失效**、要整條移除再重授（[issues #13](issues.md)）。README 教安全開法，**不教關 Gatekeeper、不教 `xattr` 移除隔離標記**。
- **規格**：只支援 Apple 晶片（arm64）；發行 `.dmg`；不做自動更新（不加 `tauri-plugin-updater`）。版號 `v0.10.0` 接續 v0.9 里程碑，`package.json`／`Cargo.toml`／`tauri.conf.json` 三處一致，release workflow 會檢查 tag 與三處相符。
- **供應鏈**：action 釘完整 commit SHA、預設 `permissions: {}`；release 分兩個 job，跑第三方套件的 build 只有讀取權限，簽來源證明與建 Release 的寫入權限只在不跑套件的 publish；ECDICT 下載驗 sha256（上游未附雜湊，採首次下載檔的雜湊）；OpenCC 釘 `1.3.1`；Rust 以 `rust-toolchain.toml` 鎖 1.96.0、`cargo --locked`。CI 不需要任何 API key。
- **授權**：App 內含轉好的 ECDICT 字典，隨附 `ECDICT-LICENSE.txt`（MIT 要求附上授權聲明）。
- **與 D10 的關係**：D10 原定「對外發布時接 Developer ID」。本決策改為**先以路線 A 發 beta**；正式版 `v1.0.0` 再接 Developer ID 簽章 + 公證（根治 #13）。

## D12 — 移除「always-on 剪貼簿監聽」死功能，定位純雙擊觸發（2026-06-23）

設定頁「進階」section 原有「always-on 剪貼簿監聽（複製即翻）即將推出」預告。經查證是**死功能**：UI 假開關（寫死 `checked={false} disabled`、未綁任何 state）＋ 後端 `always_on_monitor: bool` 死欄位（全專案零消費者，`monitor/` 只跑雙擊 ⌘C）＋ PRD §3.3/§4.1 的「選用模式」承諾。**沒有任何真正的剪貼簿監聽實作。**

- **決策**：三層**全部移除，不保留、不降級到 backlog**。
- **理由**：① 「即將推出」是對**還沒決定要做**的功能的公開承諾（已開源）；② always-on 自動監聽與 Sumi 核心定位**直接衝突**——Sumi 是「雙擊 ⌘C 才觸發、平常不監聽、隱私優先、克制」，留著承諾會讓定位自相矛盾；③ 死欄位/假開關是半成品痕跡，日後只會讓人困惑。
- **移除範圍**：`SettingsView.tsx` 整個「進階」section；`settings.rs` 的 `always_on_monitor`（struct 欄位＋default）；`api.ts` 型別；`PRD.md` §3.3/§4.1 兩處承諾（§3.3「監聽 vs 雙擊」改寫為「採雙擊觸發、平常不監聽、不做 always-on」）。
- **相容性**：`Settings` 用 `#[serde(default)]`，舊 `settings.json` 殘留 `always_on_monitor` key 會被 serde 忽略、不報錯。
- **定位收斂**：Sumi 不做 always-on，沒有模糊地帶。日後若真要重議，需重新拍板（不是「恢復一個既有開關」，而是新功能提案）。

## D11 — 多行夾帶機密整段送 MT：D3 取捨下的已知可接受風險，不收緊（2026-06-18）

對應稽核 [audit-20260618.md M4](audit-20260618.md)。**維持現狀、不收緊**，記此一筆避免日後重議。

- **情境**：MT（快翻）路徑下，`looks_like_secret`（`monitor/filter.rs:48-72`）對多行只殺 PEM/PGP 區塊；`KEY=value` 賦值規則在 `s.lines().count() > 1` 時 `return false`。所以貼整份 `.env`／多行 log（含 `api_key=sk-...` 那行）會被判 `Text`、**整段送 Google/DeepL**（含密碼那行）。
- **為何不是 bug**：這是 [D3](decisions.md)「log／程式碼照翻、寧可放行」的**刻意取捨**——多行內容的核心使用情境就是翻 log／程式碼，逐行殺會大量誤殺正常內容。
- **與紅線的關係**：紅線「疑似機密不送外部」在**單行**賦值與已知 token 樣式上仍生效；多行的張力屬 D3 已接受範圍。注意這只涉及 **MT 翻譯路徑**；Workbench 字典路徑（`gemini_define`）的機密破口已於第一批 H2 修掉（送「該字所在句」並過濾，[issues #15](issues.md)）。
- **決策**：**已知、可接受，不收緊**。維持「多行除 PEM/PGP 外照翻」。
- **若未來要收緊**（目前不做）：多行時改逐行掃 `secret_assignment_value` 與已知前綴 token，命中就**遮該行**再送（而非整段放行或整段殺）。需另行拍板再做。

## D10 — 暫不做 Developer ID 簽章（保留陌生環境第一體驗視角）（2026-06-17）

正式版（`tauri build`）目前維持 **ad-hoc 簽章**，**刻意暫不接 Developer ID 簽章 + 公證**。

- **已知代價（接受）**：cdhash 每次重打包都變 → 輔助使用授權重打包後失效（[issues #13](issues.md)）、dev 的 Keychain 反覆跳密碼。
- **理由**：**保留「陌生環境第一次使用」的測試視角**——未簽章版每次重打包都像新使用者第一次安裝，能持續在真實的「卡住」情境下驗證 onboarding（權限引導、重新檢查、疑難排解）夠不夠順。簽章後這個摩擦會消失，反而看不到第一體驗的痛點。
- **緩解**：onboarding 已加「重新檢查」鈕 + 「整條移除再重授」疑難排解（issues #13）。
- **何時做**：要對外發布／給非開發者使用時，再接 Developer ID 簽章 + 公證（一勞永逸，授權跨打包穩定保留）。
- **2026-12-10 修訂**：公開發行先走 ad-hoc（見 D13），Developer ID 簽章 + 公證延到 `v1.0.0`。

## D9 — 選單列常駐 + 隱藏 Dock（accessory）（2026-06-17）

把 Sumi 變成 macOS 選單列常駐程式：平常隱形、無 Dock 圖示、無主視窗，右上角選單列一個 icon。這是 D4 補充裡延後的「accessory／選單列終態」，現在連同 tray 一起做。

- **accessory 模式**：啟動時 `NSApplicationActivationPolicy::Accessory`——不進 Dock、不進 ⌘Tab。
- **focus 處理（D4/#4 教訓：先隔離再驗）**：accessory 下視窗預設拿不到鍵盤焦點，所以：
  - **Glance**：維持 `orderFrontRegardless`、**不** activate App → non-activating、不搶前景焦點（accessory 反而更乾淨）。
  - **Workbench / 設定視窗**：show 前先 `activateIgnoringOtherApps(true)` → 才拿得到鍵盤焦點可編輯。
  - 結論：兩條 focus 行為靠「Glance 不 activate、其餘 activate」區分，未改視窗架構。
- **tray 選單**（Tauri 內建 `tray-icon` + `image-png` feature，非新 crate）：`設定…`（開設定視窗）／停用的版本列 `Sumi vX.Y.Z`（兼關於）／`結束 Sumi`。icon 用單色 template image（`icon_as_template(true)`），隨深/淺色選單列自動配色。
- **主視窗（設定）改 `visible:false`**：平常不彈。首次啟動若**未取得輔助使用權限**才自動顯示做 onboarding；已授權則維持隱形，靠選單列「設定」叫出。沿用「關閉=隱藏不銷毀」+ Dock reopen 保險。
- tray icon 原始檔 `src-tauri/icons/tray.png`（單色 template，44px）。

## D8 — ⌘CC 的完整行為樹：有新複製→Glance / 無新複製→空白 Workbench（2026-06-17）

讓「沒有複製任何新東西時按 ⌘CC」有明確用途：開一個全空 Workbench 自己打字翻譯（順便消除「空白按 ⌘CC 帶出上次剪貼簿內容」的困惑）。

- **行為樹**（⌘CC 觸發時）：
  - **有新複製**（剪貼簿 `changeCount` 比這次手勢開始前升高）→ 照舊翻譯這次複製的內容（Glance）。
  - **無新複製**（`changeCount` 沒變）→ 開**全空** Workbench（原文欄空、游標就緒），不帶任何上次剪貼簿內容。
- **判斷用 `changeCount`、不綁時間**：第一次 ⌘C 按下時記下複製「前」的 `changeCount` 當基準（在 event tap 抓）；雙擊成立後在主執行緒讀當下 `changeCount` 比對（此時第一次複製已落地，較可靠）。十分鐘前複製過、現在空白按 ⌘CC（沒選取、changeCount 沒升高）仍正確判為「無新複製」。
- **空白路徑直接開 Workbench、跳過 Glance**（自己打字需要可編輯、會拿 focus 的視窗）；之後沿用既有 debounce 重翻管線與語言配對設定，與一般 Workbench 完全相同。
- **不改動「有新複製 → Glance」這條既有路徑。**
- **Guardrail（重要）**：**⌘CC 的分流規則到此為止——只有「有新複製 / 無新複製」兩條，別再無限增加分支。** 多一條分流就多一條使用者要記的規則，會讓「直覺操作」退化成「要背規則」。新需求請找別的入口（選單列、設定、Workbench 內動作），不要再往 ⌘CC 疊。

## D7 — Workbench 字典卡：ECDICT 英漢 + 簡化為「只留字典」（2026-06-16）

字典來源從英英（Free Dictionary API）換成英漢（ECDICT 本地 SQLite）。背景見 `docs/spike-system-dictionary.md`（為何不走系統辭典）。

**字典卡簡化（2026-06-16 修訂）**：實際使用後決定**移除下段「逐字 Gemini 文法/語境」整段**，字典卡只剩字典。
- 理由：點單字時字典就夠；逐字 Gemini 語意價值低，且原「上段+下段」在 ECDICT 查無時會對同一字**發兩個 Gemini 請求**，是 503/變慢/內容自相矛盾的根因。
- **命中字典 → 純本地真字典**（音標/詞性/中文），完全不打 Gemini。
- **查無 → 只發一個 Gemini 請求**取「AI 字義」，明確標示「AI 字義 · Gemini（字典未收錄，AI 推測）」，不做假字典框。同時涵蓋罕見技術詞（bootloader）與非英文拉丁詞（西語 sentir）。
- **語言路由**：字典區塊由「ECDICT 命中」決定，**不再用「拉丁字母=英文」猜語言**（避免西/法語誤判）。
- **錯誤處理**：查無只剩單一請求；其 503/429/網路錯誤**自動短退避重試 ≤2 次**（且僅在尚未串出 token 時），仍失敗才給友善繁中訊息，**不露原始英文錯誤**。
- **「整段語法糾正」**（句/段級，非逐字）移至 backlog 之後規劃，不在此卡。

- **資料源／授權**：ECDICT 1.0.28（`skywind3000/ECDICT`），**MIT 授權（Copyright 2025 Linwei），可隨 app 散布**。
- **打包形式**：完整版做成 SQLite 當 app resource 打包（`bundle.resources`），rusqlite 索引查詢、不全載入記憶體。**不做首次下載**（離線精神）。
- **繁中（台灣）轉換**：ECDICT 原始是簡體。**在資料準備階段離線用 OpenCC `s2twp` 轉繁中+台灣用詞**（軟體/記憶體/陣列/滑鼠/非同步…），出貨的 SQLite 已是繁中。app 執行期**不帶 OpenCC**。
  - 已知限制（先接受）：少數冷僻技術術語的兩岸差異 `s2twp` 不一定全中，可能殘留大陸譯法；之後靠 P2「使用者字典/術語庫」覆蓋，本任務不處理。
- **體積取捨**：完整版 3.4M 條（含片語）317MB 過大。**只收「單一英文單字」且有語料頻率/考試詞表/Collins-Oxford 標記者** → 5.8 萬詞、約 **8MB**（含詞形還原表）。對齊前端點單字查詢，多字片語永不會被點到故濾除。長尾罕見詞交給 Gemini fallback。
- **詞形還原（D）**：ECDICT 收原形。用 ECDICT 自帶的 `exchange` 欄（記過去式/分詞/複數/三單/比較級…）反建一張 `lemma(form→原形)` 表，打包在同一個 SQLite。查詢順序：**直接查 → 查無則用 lemma 表還原成原形再查**（wakes/woke → wake）。變化型若本身也是收錄字，direct 先命中不受影響。還原後仍查無 → Gemini fallback。約 5.5 萬筆對照，幾乎零額外成本。
- **查無 fallback**：見上方「字典卡簡化」——單一 AI 字義請求（`workbench://def-*` 事件通道），不開天窗。
- **Session 快取（E）**：lazy + in-memory（前端 Map），**鍵 = 還原後原形 + 語言方向**（故 wakes/waking 命中同一筆）。快取「字典結果 或 單一 AI 字義」；同一 Workbench 內重複點同字秒回、查無時不再打 Gemini。**不預載**（只為真實點擊付費，呼應隱私）。**applyInput（關閉再開）時清空** → 天然的「重新整理」。查無需待 AI 字義結束才算可命中（避免回放半成品）。
  - 查詢層順序：`點字 → 詞形還原 → 用原形查快取 → 命中即回；未命中才查 ECDICT；查無才發單一 AI 字義 → 完成存回快取`。
- **新增 crate**：`rusqlite`（`bundled`，內建 SQLite，不依賴系統庫）。OpenCC 只是建置工具（`pip3 install opencc`），非 app 依賴、非 Rust crate。
- **大檔處理**：產物 `src-tauri/resources/ecdict.sqlite` **不進 git**（`.gitignore`），由 `npm run build:dict`（`scripts/build-dict.py`）下載 pin 住的 ECDICT + 轉繁 + 產生。下載來源/版本 pin 在腳本內。**build / tauri dev 前需先跑 `npm run build:dict`**（README 與 CLAUDE.md 指令區已註明）。
- **隱私**：字典查詢全本地、零外送；只有查無時的單一 AI 字義才走 Gemini（需網路）。

## D6 — 語言配對模式（2026-06-15）

> **部分被 D14 取代（2026-12-11）**：來源語言改在本機判斷、配對模式「先判斷、只翻一次」；下方「偵測方式＝方案 A」僅在 MT 路徑且本機判斷不可用時參考。

讓目標語言依偵測到的來源自動決定，免反轉鈕、一個設定通吃雙向。邏輯放在語言/路由層（`router.rs`），Glance 與 Workbench 共用。

- **兩種模式（互斥）**：`固定目標語言`（舊行為保留）、`語言配對`（新增）。
- **預設**：**語言配對**，`我的語言 = 繁中(zh-TW)`、`對照語言 = English(en)`（主要使用者＝台灣工程師）。既有 settings.json 缺欄位時，serde default 自動補成此預設。
- **命名**：UI 用「我的語言 ⇄ 對照語言」，**不要**用「翻譯語言/目標語言」這類會混淆來源/目標的詞。
- **路由規則**（我的語言 A、對照語言 B）：來源=B → A；來源=A → B；其他外語 → A；偵測不到 → A。**只有 B 享雙向，其餘外語一律 fallback 到 A。**
- **偵測方式＝方案 A**：先翻成 A，若偵測出來源就是 A（基底語言相同）才回頭翻成 B。Google/DeepL 共用、用 provider 內建偵測、最常見情境（讀外語）只 1 次呼叫；只有「寫我的語言→對照語言」方向會多 1 次 MT 呼叫。**不需新 crate。** 基底語言比對（zh-TW/zh-CN/zh 視為同語言）；A、B 基底相同（如 繁中⇄簡中）無法靠偵測分辨方向 → 不切換。
- **Workbench 顯示**：配對模式下 toolbar 顯示解析後的目標（唯讀「→ 繁中/EN」），不給固定下拉；固定模式維持可選下拉。
- **（2026-12-13 修訂，Kim 拍板）配對模式加「反轉方向」按鈕**：在配對的兩種目標語言之間切換（→ 繁中 ⇄ → EN），只覆寫這一次、不改全域設定；關閉重開或帶入新原文時重置回自動判斷；快取鍵用切換後的目標語言。用途：本機語言判斷（D14／決策 C）誤判時，使用者當場修正。
- 快取鍵改用「路由簽章」（模式 + 語言）而非單一 target，避免不同方向互相污染。

## D1 — MT provider：Google 預設、DeepL 可切換（2026-06-12）

> **部分被 D14 取代（2026-12-11）**：預設引擎改為依機器能力選（裝置端模型 → Apple Translation → Google／DeepL）。Google 仍是 MT 層的預設、DeepL 可切換。

- `providers/` 以統一 trait（`MtTranslator`）抽象，Google Cloud Translation v2 與 DeepL 各一個 adapter。
- **Google 為預設**：付費 API 不用使用者內容訓練。
- 切換到 DeepL 時，設定頁**當下顯示提醒**：DeepL 免費層（key 以 `:fx` 結尾）可能用送出的文字改善服務，付費 Pro 才預設不訓練。
- 來源語言用 provider 內建 auto-detect，不另裝語言偵測庫。
- 目標語言預設繁中（台灣，`zh-TW`），可在設定改。DeepL 語言碼映射：`zh-TW→ZH-HANT`、`zh-CN→ZH-HANS`、`en→EN-US`。
- API key 一律存 macOS Keychain（service `com.kimj.sumi`），key 不回傳前端、不進 log、不進檔案。
- **Google key 走 header `X-Goog-Api-Key`，不放 URL query**（2026-06-18 修，audit H1 / [issues #14](issues.md)）：query string 會被 reqwest 連線錯誤的 Display 帶進 log，違反「key 不進 log」紅線。DeepL/Gemini 本就走 header。另加 `providers::redact_secrets` 在 `Network` 錯誤建構點遮 `key=…`，作為「未來任何 reqwest error 進 log」的縱深防線。
- MT 是一次回傳整段，**不做假串流**；等待狀態用朱色筆鋒 loading。真串流等 LLM（P1）。

## D2 — 權限流程：先自己說明，再跳原生框（2026-06-12）

> 2026-12-16 已由 D15 修訂：權限改用「輸入監控」，「啟用權限」同時打開設定頁。實測（macOS 27.3）：授權後需重開 Sumi（D15-C）。以下為原決策。

1. 首次啟動顯示 Sumi 自己的說明（為什麼需要、不記錄輸入內容）。
2. 使用者按「啟用權限」才呼叫 `AXIsProcessTrustedWithOptions(prompt=true)`——原生框一個 session 只跳一次，所以不在啟動時自動呼叫。
3. 另留「打開系統設定」手動按鈕（給關掉原生框的人）。
4. 前後端輪詢 trust 狀態，授權後自動開始監聽（event tap 在權限就緒後才建立，免重啟）。
5. 防呆文案：「若 10 秒內沒反應，重新啟動 Sumi 一次」。

## D3 — 過濾層規則：機密寧可錯殺，其餘寧可放行（2026-06-12）

判定順序（`monitor/filter.rs`，全部有單元測試）：

1. **複製檔案**（NSPasteboard 含 `public.file-url`）→ 靜默 no-op。
2. 空白 → no-op。
3. **整段是純 URL / 檔案路徑** → 靜默不翻（比機密先判，兩者都不送出所以順序不影響安全）。
4. **機密** → 永不送出，浮窗顯示「已略過可能的機密內容」（不顯示原文、不進 log）：
   - 含 `PRIVATE KEY-----` / `-----BEGIN PGP` 區塊（唯一的多行殺規則）。
   - 單行 `password/secret/token/api_key = value` 賦值。
   - 整段為單一 token 且符合：已知前綴（`sk-`、`ghp_`、`AKIA…`、`AIza`、`xoxb-` 等）／JWT／≥32 碼 hex／≥40 碼 base64／通用密碼樣式（含數字+符號+字母）。
5. **log / 程式碼照翻**（核心情境）；多行內容除規則 4-a 外一律放行。
6. 超過 2000 字 → 只翻前 2000 字並顯示「（已截斷）」。
7. 與上次相同內容 → 不重打 API（快取直接回放，浮窗照樣出現）。

## D4 — Glance 浮窗：真 NSPanel，不吃 git dependency（2026-06-12）

- 用 objc2-app-kit 自寫 glue：Tauri 視窗建立後以 `object_setClass` 換成自訂 NSPanel 子類（`canBecomeKeyWindow=false`）+ `nonactivatingPanel` style mask。**不用 tauri-nspanel**（僅 git dep，供應鏈風險）。
- 顯示走 `orderFrontRegardless`、隱藏走 `orderOut`，全程不搶 focus，點擊浮窗也不會啟用 App。
- 浮窗永遠拿不到鍵盤焦點 → `Esc`、點浮窗外關閉都由**全域 event tap** 處理（tap 同時訂閱滑鼠按下事件）。
- 關閉條件：`Esc`／點浮窗外／閒置（預設 6s，可調）。翻譯中不算閒置：結果或錯誤出來才開始倒數，翻譯中只有 60 秒安全上限（issues #31）。
- 透明圓角需要 Tauri `macos-private-api` feature（官方 feature flag，非第三方）。

### D4 補充 — App 形態與「搶焦點」的釐清（2026-06-13）

- **Glance 唯讀是設計，不是 bug**：浮窗不能在裡面打字；「在浮窗內編輯原文＋即時重翻」是 Workbench（P1）的事。曾誤把「無法在浮窗內打字」當成搶焦點 bug。
- 真正要驗的是「浮窗出現時，底下原本的 App 能不能繼續打字」——non-activating panel 已滿足，**毋需把 App 設成 accessory**。
- 一度為了解這個（不存在的）問題把 App 改成 accessory（背景代理），結果：① 沒 Dock 圖示 ② 設定視窗關掉後要重啟才能再開（還沒做選單列圖示）。**P0 決定維持一般 App**（有 Dock 圖示、設定隨時可開）。
- accessory／選單列常駐形態延後到有選單列圖示時一起做（呼應 PRD「常駐工具」終態）。
- 教訓：表象（閃退、狂跳密碼）當時其實是 ResizeObserver 凍結視窗高度 + Keychain 每次讀都跳密碼兩個獨立 bug，不是 accessory 造成；別被表象帶著改架構。

## D5 — Workbench（P1）：字典來源、Gemini 串流、focus（2026-06-14）

- **字典資料源（第一段「真字典」）**：選 **Free Dictionary API（dictionaryapi.dev）**。免 key、提供音標／詞性／英文釋義；查無此字回 404 → 視為 `None`（正常情況非錯誤）。英漢釋義（有道／mdict）延後。中文語境交給第二段 Gemini。
- **Gemini（LLM）**：model `gemini-2.0-flash`（常數，易換版）。key 存 Keychain，account `gemini_api_key`，與 MT 的 key 分開管理（不塞進 MT 的 `Provider` enum）。
- **真 token 串流**：用 reqwest 的 `chunk()` 逐塊讀 SSE（`?alt=sse`），以 **bytes 緩衝、只解碼整行**避免在 chunk 邊界切斷 CJK 多位元組字元。token 經 `workbench://llm-*` 事件串給前端，套朱色筆鋒游標。**不需新 crate**（`chunk()` 不在 `stream` feature 後面）。
- **focus 行為**：Workbench 是**一般視窗**（`show()` + `set_focus()` 拿鍵盤焦點），與 Glance 的 non-activating panel 相反。沿用 P0「維持一般 App」的結論，不動 accessory。
- **過濾層沿用**：重翻路徑一樣過 `filter::classify`；機密內容仍 `Secret` 不送出（紅線）。Workbench 是主動編輯，URL/路徑照翻（仍經機密過濾）。
- **字典 ≠ LLM 的落實**：字典卡兩段，上段純字典資料（不經 LLM）、下段標明 Gemini，視覺與資料來源都分開。
- **P1 全程未新增任何 crate**：字典 + Gemini + 串流全用既有 reqwest + Tauri events。

## 歷史決策（spike-01）

- 全域監聽：手寫 CGEventTap（core-graphics），**不用 rdev**（macOS 26 上一按鍵就 crash，見 docs/spike-01.md）。
- 雙擊判定需兩次按下之間有 release + 排除 autorepeat。
- `time` crate 釘 0.3.47（0.3.48 與 rustc 1.96 coherence 衝突）。
