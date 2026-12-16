# Sumi

[English](README.md) | 繁體中文

> 複製任何文字 → 立刻看懂 → 想深入就展開細修。
> 專為 macOS 開發，不打斷工作流的雙語工作台。

**Sumi** 是一個常駐在 macOS 選單列的翻譯工具。在任何 App 反白文字、快速按兩下 `⌘C`，譯文浮窗就出現在游標旁邊——**不搶你的焦點、不打斷你正在打的字**。瞄一眼就懂的時候它快閃即關；需要逐字查詞、改原文重翻的時候，一鍵展開成可編輯的雙語工作台。

平常它是隱形的：沒有 Dock 圖示、不進 `⌘Tab`，只在右上角選單列留一枚墨色小印。

![Sumi Glance 演示：雙擊 ⌘C，譯文浮窗淡入](docs/images/Sumi_Glance_demo.gif)

---

每天看英文、日文，你的日常是不是這樣？

- 讀個 Log、刷個技術文件、看個 Jira，遇到不懂的詞，每次都要 ⌘C、切換到瀏覽器、貼進 Google 翻譯、看完再切回原本的 App。一天重複幾十次，專注力早就被切碎了。
- 翻譯彈窗工具不少（Easydict、Pot…），各有所長。但當你要把客戶的破英文改對、或者要把自己的中文寫法調成道地的英文 Email，你要的是兩件事同時成立：瞄一眼時浮窗不搶焦點，需要動手時能就地展開來改。

Sumi 就是為此而生：Glance 浮窗不搶焦點；按 ⌘↩，原文連同譯文一起展開成雙語工作台，改原文只要停頓一下就自動重翻。

---

## 主要功能

### 1. Glance（速查模式）—— 瞄一眼就懂，快閃即關

- 雙擊 ⌘C 即時觸發：第一次 ⌘C 照常複製，300ms 內按第二次才叫出浮窗，絕不跟正常複製打架。
- 不打斷手頭工作：浮窗是 macOS 的 non-activating panel，它浮現時，你的游標依然在原本的編輯器裡，你可以一邊看著譯文，一邊繼續打你的 Code 或 Email。
- 極速淡出：按 Esc、點浮窗外面、或者放著不管 6 秒，它就會自己優雅地淡出。

### 2. Workbench（工作台模式）—— 邊讀邊改的雙語校對桌

- 在 Glance 浮窗按 ⌘↩（或點展開），就會拉開成雙欄工作台。
  > Sumi 只聽不攔，原本的 App **也會收到同一個 ⌘↩**：游標停在郵件或聊天輸入框時可能把訊息送出，這時請改點「展開」。
- 會自動重翻的原文框：原文是可以編輯的！你改動原文，停頓 400ms 就會自動幫你重翻。非常適合用來反覆微調你想寫的英文 Email 或 PR 敘述。
- 點字查字典：點擊原文裡的任何英文單字，立刻跳出本地字典卡。
- 空白畫布：如果沒有複製任何東西，直接雙擊 ⌘C，會直接開一個乾淨的 Workbench 讓你當成臨時的翻譯沙盒。

### 那些為工程師與重度使用者設計的小細節

- 智慧語言配對，免手動切換
  設定好「我的語言 ⇄ 對照語言」（例如 繁中 ⇄ English），Sumi 會自己偵測來源判定翻譯方向。讀英文直接出繁中；寫中文直接變英文，再也不用去點那個反轉按鈕。
- 全本地、零外送的英漢字典（ECDICT）
  點字查詢使用的是打包在本機的 SQLite 字典，支援詞形還原（wakes、woke 都查得到 wake），全程離線、秒回、絕不外流隱私。只有字典真的查不到的字，才會標示「AI 推測」並走 Gemini 補位。
- 日式水墨美學
  墨色字、紙白底、一枚朱印。Loading 的時候不是無聊的藍色轉圈圈，而是一筆朱色的筆鋒揮毫。

![Sumi Workbench 演示：可編輯原文、即時重翻、點字查字典](docs/images/Sumi_Workbench_demo.gif)

---

## 技術選型

- **框架**：[Tauri](https://tauri.app/)（Rust 後端 + React 前端）。比 Electron 應用輕量許多，適合常駐。
- **平台**：macOS only，不做跨平台抽象層。
- **翻譯引擎**：快翻走 MT（Google Cloud Translation / DeepL）；深度理解與 AI 字義走 Gemini。
- **字典**：[ECDICT](https://github.com/skywind3000/ECDICT) 英漢資料，離線打包成 SQLite。

更完整的「做什麼／為什麼」見 [docs/PRD.md](docs/PRD.md)，已拍板的技術決策見 [docs/decisions.md](docs/decisions.md)。

---

## 安裝

> 需要 **Apple 晶片（M 系列）的 Mac**。Intel Mac 請改用下方「從原始碼編譯」。

1. 到 [Releases](https://github.com/kimjcode/sumi-translate/releases) 下載最新的 `Sumi-<版本>-arm64.dmg` 與同名的 `.sha256` 檔。
2. **先驗證下載檔**（在存放下載檔的資料夾執行）：

   ```bash
   shasum -a 256 -c Sumi-*-arm64.dmg.sha256
   gh attestation verify Sumi-*-arm64.dmg --repo kimjcode/sumi-translate
   ```

   第一行應顯示 `OK`：檔案完整、沒有損壞。第二行需要 [GitHub CLI](https://cli.github.com)，它證明這個檔案是本 repo 的 GitHub Actions 從公開原始碼打包的，不是有人手動上傳的；應顯示 `✓ Verification succeeded!`。這是比較強的檢查。
3. 打開 dmg，把 `Sumi.app` 拖進「應用程式」資料夾。
4. 打開 Sumi。第一次 macOS 會跳出「**未打開「Sumi.app」**」，說 Apple 無法驗證它是否為惡意軟體，因為 Sumi **沒有經過 Apple 公證**。按「**完成**」。
5. 到 **系統設定 → 隱私權與安全性**（較新的 macOS 叫「**裝置控制和資料取用**」），往下捲到「**已阻擋「Sumi.app」以保護你的 Mac。**」那一行，按旁邊的「**強制打開**」。
6. 最後會再問一次「**要打開「Sumi.app」嗎？**」，按「**強制打開**」，需要時輸入密碼。只需要做一次。
7. 依「首次設定」授權輸入監控。

> **為什麼沒有公證？** 公證需要付費的 Apple Developer 會員。目前改用公開打包＋校驗碼＋來源證明，讓你自己能驗證（步驟 2），理由見 [docs/decisions.md](docs/decisions.md) D13。**請不要為了開啟 Sumi 而關閉 Gatekeeper。**

> **更新到新版後**，先前的「輸入監控」授權可能失效，需要整條移除再重新授權（見「首次設定」）。這是未公證版本的已知代價，之後接上正式簽章就會消失。

## 從原始碼編譯

### 前置需求

- **macOS**
- **Rust**（stable）：`curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh`（見 [rustup.rs](https://rustup.rs/)）
- **Node.js 18+ 與 npm**：用 [Homebrew](https://brew.sh/) `brew install node`，或 [nvm](https://github.com/nvm-sh/nvm) 裝 18 以上版本
- **Xcode Command Line Tools**：`xcode-select --install`
- **Python 3 + OpenCC**（**只用於建置字典**，不是 App 執行期依賴）：macOS 內建 Python 3，或 `brew install python`；再 `pip3 install opencc`

### 編譯與啟動

```bash
git clone https://github.com/kimjcode/sumi-translate.git
cd sumi-translate
npm install
npm run build:dict     # ★ 首次必跑！產生 Workbench 英漢字典
npm run tauri dev      # 開發模式啟動
```

> **`npm run build:dict` 第一次一定要跑。** 它會下載 ECDICT、用 OpenCC 簡轉繁，產生 `src-tauri/resources/ecdict.sqlite`（約 1 分鐘，產物不進 git）。**沒跑過的話 Workbench 點字字典會整段查無**（只能退回 Gemini 補充）。換 ECDICT 版本只改 `scripts/build-dict.py` 頂部的 pin。

打包成 `.app`：

```bash
npm run tauri build
```

---

## 首次設定

首次啟動會自動跳出設定視窗引導你完成。之後 Sumi 平常隱形，需要時從選單列的墨印 →「設定…」再打開。

### 1. 授予「輸入監控」權限

Sumi 靠雙擊 `⌘C` 觸發，這需要 macOS 的**輸入監控（Input Monitoring）**權限。這個權限只能聽鍵盤，不能讀你的資料、也不能控制其他 App。Sumi **不要求**「輔助使用」（macOS 27.3 起改名「覆蓋系統與 App 防護」，範圍大得多）。

點設定裡的「啟用權限」按鈕，Sumi 會打開「**系統設定 → 隱私權與安全性 → 輸入監控**」；macOS 27.3 起不一定會跳出詢問視窗，請按「＋」加入 Sumi 並打開開關（需要輸入密碼）。如果設定頁提醒「還沒收到按鍵」，請從選單列結束 Sumi 再重新打開。

> Sumi 只聽不攔，不會擋下或改動你的按鍵；只偵測觸發鍵，**不記錄你打的任何內容**。

> **權限授權後失效？**（未簽章版的已知狀況）
> 目前提供的是未經 Apple 簽章的版本，每次更新版本或重新打包後，先前的授權可能失效（清單顯示開著、卻沒作用）。解法：到「輸入監控」清單把 **Sumi 整條移除（−），再按＋重新加入**（只切換開關沒用）。設定頁有「重新檢查」鈕協助你確認。
> 為什麼暫不簽章：見 [docs/decisions.md](docs/decisions.md)。

### 2. 貼上 API key

到「設定 → 翻譯引擎」，貼上 **Google Cloud Translation** 的 API key（或改用 DeepL）。進階的 AI 字義功能可另外貼 **Gemini** key（只在字典查無某字時用；字典本身免 key、離線運作）。

> **還沒有 key？** 申請步驟、費用與安全設定見 [docs/setup-google-api.md](docs/setup-google-api.md)。
> key 只存於 macOS Keychain，不寫進任何檔案。

### 3. 選擇語言

預設是「語言配對 繁中 ⇄ English」（自動判斷翻譯方向）。可改對照語言，或切換成「固定目標語言」。

---

## 給開發者：從原始碼執行時的注意事項

> 以下只在你**自己 build／用 `npm run tauri dev` 跑**時相關；直接使用打包好的 App 可略過。

- **輸入監控權限**要授予給「啟動指令的那個 App」——dev 模式下通常是你的終端機（Terminal／iTerm／VS Code），不是 Sumi 本身。
- **每次啟動後第一次翻譯，可能跳一兩次 Keychain 密碼框**：因為 `tauri dev` 的 binary 未簽章、每次重編都不同，Keychain 認不得它。打包成正式 App 後此提示消失。

---

## 隱私

Sumi 的使用者常會複製 log、內部 Jira，也可能不小心複製到密碼。每次翻譯都把這些丟給第三方 API 是真實風險，所以 Sumi 把隱私當紅線在寫程式。以下這些**已落實於程式碼**：

- **API key 只存 macOS Keychain**——不回傳前端、不進 log、不進任何檔案。
- **翻譯送到哪裡**：沒有 Google／DeepL key 時在 Mac 本機翻譯（較新的 macOS 上用 Apple 裝置端模型與 Apple 翻譯）。**填了 key 之後，預設的「自動」會先把剪貼簿文字送到該服務**，離線或失敗才改用本機（浮窗會說明原因）。想讓文字留在本機，到「設定 → 翻譯順序」選「本機優先」或「僅限本機」。
- **疑似機密內容永不送出**：密碼、API key、token、JWT、PEM/PGP 區塊等樣式會被攔下，浮窗顯示「已略過可能的機密內容」，原文不送、不進 log。
- **任何 log 都不含剪貼簿內容**——只記字元數與耗時。打包版的 log 寫在 `~/Library/Logs/Sumi/sumi.log`（超過 1MB 時啟動清空；時間為 UTC），開發版輸出到終端機。
- **字典查詢全本地、零外送**；只有字典查無的字才走 Gemini（需網路，且明確標示）。
- **不永久儲存剪貼簿內容**（本地歷史為選用、預設關閉）。

> 取捨透明：為了能正常翻譯 log／程式碼，**多行內容**除了 PEM/PGP 區塊外採「寧可放行」策略（若整份多行 `.env` 含密碼那行也會一起送 MT）。這是刻意的設計取捨，理由與未來收緊方式記在 [docs/decisions.md](docs/decisions.md)（D3、D11）。

未來路線：支援本地模型（Ollama 等），讓敏感內容全程不出機器。

---

## 開發與測試

```bash
cd src-tauri && cargo test --lib   # 過濾規則、雙擊判定、provider 解析等純邏輯單元測試
```

OS 層監聽（CGEventTap）與浮窗行為依專案慣例採**手動整合測試**（全域鍵盤事件難以穩定地寫單元測試）。

專案文件：

- 申請 Google API key：[docs/setup-google-api.md](docs/setup-google-api.md)
- 產品需求 [docs/PRD.md](docs/PRD.md) · UI 規格 [docs/ui-spec.md](docs/ui-spec.md)
- 設計決策 [docs/decisions.md](docs/decisions.md) · 缺陷清單 [docs/issues.md](docs/issues.md) · 點子池 [docs/backlog.md](docs/backlog.md)
- Spike 報告：[docs/spike-01.md](docs/spike-01.md)（觸發／權限／剪貼簿）· [docs/spike-system-dictionary.md](docs/spike-system-dictionary.md)（為何改用 ECDICT 而非系統辭典）

---

## License

[MIT](LICENSE)。

字典資料來自 [ECDICT](https://github.com/skywind3000/ECDICT)：Sumi 在建置時（`npm run build:dict`）下載 ECDICT 並轉為本地 SQLite，**字典資料不隨原始碼散布**（產物已列入 `.gitignore`）；Releases 的 App 內含轉好的字典，並附上 ECDICT 的授權聲明（`Sumi.app/Contents/Resources/resources/ECDICT-LICENSE.txt`）。ECDICT 採 MIT 授權（Copyright 2025 Linwei），可自由使用。
