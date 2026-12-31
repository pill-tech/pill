<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="assets/brand/pill-dev-lockup-on-dark.svg" />
    <source media="(prefers-color-scheme: light)" srcset="assets/brand/pill-dev-lockup-on-light.svg" />
    <img alt="pill.dev" src="assets/brand/pill-dev-lockup-on-dark.svg" width="280" />
  </picture>
</p>

<div align="center">

[简体中文](README.zh-CN.md) | **繁體中文** | [English](README.md)

</div>

<p align="center">
  <strong>同一個專案裡平行執行多個代理，上下文即時同步。</strong><br />
  開源、本機優先、自託管的多代理工作區 | 支援 macOS 與 Linux | <a href="https://pill.dev/github/zh-tw-readme">中文安裝指南</a> | <a href="https://github.com/pill-tech/pill/releases/latest">Releases</a> | <a href="https://pill.dev/discord">Discord (English)</a>
</p>

---

在「帳單匯出服務」這類實際開發專案中，同時開兩個對話串處理後端實作與 PR 審查時，只要規格中途調整一個欄位精度，常見做法得手動切視窗逐一貼上。

在 Pill 裡，每個專案都有獨立的本機中樞記憶、知識庫與留言板：一邊改完需求，旁邊平行執行的代理會直接讀取最新規範、重跑測試並修正 PR Diff，最後把需要你拍板的改動以請求送到收件匣，等你核准或先延後。介面現已支援原生繁體中文，且介面語言與代理回覆語言完全分開——你可以用繁中介面，直接以中文、英文或中英混寫提問。

<p align="center">
  <img alt="Pill 繁體中文桌機介面：帳單匯出服務專案內雙對話串共用上下文，更新 PR Diff 並送進收件匣等待核准" src="assets/screenshots/zh-tw-desktop-s02.png" width="880" />
</p>

## 系統需求與模型前提

- **系統需求：** 需在 macOS（Apple Silicon 或 Intel）或 Linux（`x86_64` 或 `ARM64`）機器上執行本機中樞。目前未提供 Windows 桌機安裝檔。
- **自備模型帳號或 API Key：** 接上你現有的支援模型帳號或 API Key，一個就能開始，支援 Claude、ChatGPT、Gemini（Antigravity）、OpenCode、Pi、Muse 等引擎（harness）。Pill 不內含免費模型額度，也不承諾離線本機推論或所有服務商在任何地區皆可使用。

## 安裝方式

完整繁體中文安裝指南與下載選項：[https://pill.dev/github/zh-tw-readme](https://pill.dev/github/zh-tw-readme)

在 macOS 或 Linux 終端機執行一行指令：

```bash
curl --proto '=https' --tlsv1.2 -fsSL https://pill.dev/install.sh | bash
```

指令碼會詢問要安裝的選項，並在驗證發布簽章與校驗碼無誤後才執行下載內容：

1. **桌機應用**：在本機獨立視窗中執行 Pill。
2. **伺服器常駐中樞**：適合伺服器、VM 或無螢幕 Mac 的背景中樞，透過手機或瀏覽器開啟。
3. **加入現有中樞**：讓這台機器接入你已執行的中樞，供代理執行工作。

也可以手動安裝桌機應用：

### macOS

從[中文安裝指南](https://pill.dev/github/zh-tw-readme)或 [GitHub Releases](https://github.com/pill-tech/pill/releases/latest) 下載通用 `.dmg`（支援 Apple Silicon 與 Intel），開啟後將 Pill 拖進「應用程式」資料夾；或透過 Homebrew 安裝：

```bash
brew install --cask pill-tech/tap/pill
```

### Linux

先執行 `uname -m` 確認處理器架構（`x86_64` 對應 `x64`，`aarch64` 或 `arm64` 對應 `arm64`），再從[中文安裝指南](https://pill.dev/github/zh-tw-readme)或 [GitHub Releases](https://github.com/pill-tech/pill/releases/latest) 下載對應套件。在下載資料夾中將 `v` 設為版本號（例如 `v=1.0.4`），再執行：

| 發行版與格式 | 本機安裝指令 |
| --- | --- |
| Ubuntu / Debian (`.deb`) | `sudo apt install ./Pill-v$v-linux-$(uname -m).deb` |
| Fedora / RHEL (`.rpm`) | `sudo dnf install ./Pill-v$v-linux-$(uname -m).rpm` |
| 通用 Linux (`.AppImage`) | `chmod +x ./Pill-v$v-linux-$(uname -m).AppImage && ./Pill-v$v-linux-$(uname -m).AppImage` |

### 指令碼與伺服器

直接帶入參數即可略過互動確認。將常駐中樞設定為背景服務（Linux 使用 `systemd`，macOS 使用 `launchd`）：

```bash
curl --proto '=https' --tlsv1.2 -fsSL https://pill.dev/install.sh | bash -s -- --hub
```

其他非互動參數：`--desktop`（桌機應用）、`--hub-only`（僅安裝中樞，不在本機執行 `pill-node`）、`--node`（將本機設定為現有中樞的常駐節點）、`--cli-only`（僅安裝 `pill` CLI 與相關程式）。無頭伺服器參數、資料夾設定與升級步驟見 [Install a release](README.md#install-a-release) (English)。

### iPhone、iPad 與 Android

- **iPhone 與 iPad：** 前往 [App Store](https://pill.dev/dl/ios) 下載。
- **Android：** 前往 [Google Play](https://pill.dev/dl/android) 下載，或透過 [Pill 官方 F-Droid 套件庫](https://fdroid.pill.dev/) 安裝（同一頁面也提供直接下載的 APK，安裝前請核對該頁列出的指紋與 SHA-256 校驗碼；F-Droid 版本不含推播通知）。

iOS 與 Android 版皆為配對用戶端，須先在 Mac 或 Linux 上執行中樞後再配對使用，本身不執行 `pill-node` 或代理。

## 隱私與安全邊界

- **本機優先、專案隔離：** 你的紀錄、對話串內容、知識庫、交付成果與專案記憶皆儲存在你自己的中樞上；不同專案之間互不混用上下文，敏感金鑰密封在保險庫（`keys.db`）中，不寫入對話串紀錄。
- **零應用遙測：** Pill 應用程式內不含分析 SDK，也不傳送當機回報。
- **透明的網路邊界：** 你送給代理的提示詞與上下文會傳送至你所選的模型服務商；預設情況下，Pill 會檢查自身與已安裝引擎 CLI 的更新，並按需求下載必要元件（如隔離 VM 映像檔或雲端沙箱所需的 `pill-node`）；`pill.dev` 網站採用無 Cookie 的隱私保護統計。完整對外網路清單見 [`SECURITY.md`](SECURITY.md) (English)，回報安全漏洞請來信 `security@pill.dev`。

## 原始碼編譯、文件與授權

- **從原始碼編譯：** 需 Rust（由 `rust-toolchain.toml` 鎖定版本）與 Node.js 22.4+，步驟見 [Build from source](README.md#build-from-source) (English) 與 [Reproducible builds](pill/docs/reproducible-builds.md) (English)。
- **技術文件：** [架構說明](pill/docs/architecture.md) (English) | [完整英文 README](README.md) (English) | [安全清單 `SECURITY.md`](SECURITY.md) (English) | [最新 Releases](https://github.com/pill-tech/pill/releases/latest)
- **社群與回報：** [Pill Discord](https://pill.dev/discord) (English) | [GitHub Issues](https://github.com/pill-tech/pill/issues)
- **開源授權：** 採用 [MIT License](LICENSE) 授權（第三方元件授權見 [`NOTICE`](NOTICE) 與 [`THIRD_PARTY_NOTICES.md`](THIRD_PARTY_NOTICES.md)）。

<!-- Source English README.md SHA: b768b7e -->
