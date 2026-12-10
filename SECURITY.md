# Security

## 回報漏洞

請**不要**開公開 issue。請用 GitHub 的私密回報：本 repo 的 **Security → Report a vulnerability**。
收到後會盡快回覆，修好後再公開說明。

## 安全模型

- **API key 只存 macOS Keychain**：不寫進任何檔案、不回傳前端、不進 log。
- **外部 API 只從 Rust 後端呼叫**（`src-tauri/src/providers/`），前端不直接連第三方。
- **疑似機密不送出**：密碼、API key、token、JWT、PEM/PGP 區塊等樣式會被攔下，不送任何外部 API。多行內容的取捨見 [docs/decisions.md](docs/decisions.md) D3、D11。
- **log 不含剪貼簿內容**，只記字元數與耗時。
- **只在雙擊 `⌘C` 時讀剪貼簿**，平常不監聽（D12）。輔助使用權限只用來偵測觸發鍵，不記錄按鍵內容。

## 發行檔

- 每個 Release 都由 GitHub Actions 從公開原始碼打包（`.github/workflows/release.yml`），附 sha256 校驗碼與 build provenance。驗證方式見 [README 的「安裝」](README.zh-Hant.md#安裝)。
- 發行檔只有 **ad-hoc 簽章**，沒有 Apple 公證（D13）。請不要為了開啟 Sumi 而關閉 Gatekeeper。
- 建置時下載的 ECDICT 字典會驗 sha256；Rust 與 npm 依賴由 `Cargo.lock`、`package-lock.json` 鎖定。
