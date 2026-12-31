<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="assets/brand/pill-dev-lockup-on-dark.svg" />
    <source media="(prefers-color-scheme: light)" srcset="assets/brand/pill-dev-lockup-on-light.svg" />
    <img alt="pill.dev" src="assets/brand/pill-dev-lockup-on-dark.svg" width="280" />
  </picture>
</p>

<div align="center">

**简体中文** | [繁體中文](README.zh-TW.md) | [English](README.md)

</div>

<p align="center">
  <strong>在同一个项目里并行运行多个智能体，上下文自动同步。</strong><br />
  开源、本地优先、自托管的多智能体工作区 | 支持 macOS 与 Linux | <a href="https://pill.dev/github/zh-readme">中文安装指南</a> | <a href="https://github.com/pill-tech/pill/releases/latest">Releases</a> | <a href="https://pill.dev/discord">Discord (English)</a>
</p>

---

在“账单导出服务”这类真实研发项目里，同时开两个智能体分别负责后端实现与 PR 审查时，中途只要改一个字段精度，传统做法得自己切窗口逐个复制粘贴。

在 Pill 里，每个项目拥有独立的本地中枢记忆、知识库与留言板：你在主会话改完需求，旁边并行的智能体会直接读到更新，重跑校验并刷新 PR Diff，再把需要拍板的改动作为请求送到收件箱等你批准或延后。界面现已原生支持简体中文，且界面语言与智能体回复语言解耦——你可以用中文菜单，同时以中文、英文或中英混写自然提问。

<p align="center">
  <img alt="Pill 简体中文桌面界面：账单导出服务项目内双会话共享上下文，更新 PR Diff 并推送收件箱等待批准" src="assets/screenshots/zh-cn-desktop-s01.png" width="880" />
</p>

## 运行要求与模型前提

- **系统要求：** 需要 macOS（Apple Silicon 或 Intel）或 Linux（`x86_64` 或 `ARM64`）机器运行本地中枢。目前暂不提供 Windows 桌面安装包。
- **自带模型账号或 API Key：** 接入你已有的受支持模型账号或 API Key，一个即可开始，支持 Claude、ChatGPT、Gemini（Antigravity）、OpenCode、Pi、Muse 等引擎（harness）。Pill 不附带免费模型额度，也不承诺离线本地推理或所有服务商在任意地区均可用。

## 安装

完整中文安装指南与安装包下载：[https://pill.dev/github/zh-readme](https://pill.dev/github/zh-readme)

在 macOS 或 Linux 终端运行一行命令：

```bash
curl --proto '=https' --tlsv1.2 -fsSL https://pill.dev/install.sh | bash
```

脚本会询问要安装的组件，并在校验发布签名与校验和通过后才运行下载内容：

1. **桌面应用**：在本机独立窗口中运行 Pill。
2. **服务器常驻中枢**：适合服务器、VM 或无显示器 Mac 的后台中枢，通过手机或浏览器打开。
3. **加入已有中枢**：让这台机器接入你已运行的中枢，供智能体执行工作。

也可以手动安装桌面应用：

### macOS

从[中文安装指南](https://pill.dev/github/zh-readme)或 [GitHub Releases](https://github.com/pill-tech/pill/releases/latest) 下载通用 `.dmg`（支持 Apple Silicon 与 Intel），打开后将 Pill 拖入“应用程序”文件夹；或通过 Homebrew 安装：

```bash
brew install --cask pill-tech/tap/pill
```

### Linux

先运行 `uname -m` 确认 CPU 架构（`x86_64` 对应 `x64`，`aarch64` 或 `arm64` 对应 `arm64`），再从[中文安装指南](https://pill.dev/github/zh-readme)或 [GitHub Releases](https://github.com/pill-tech/pill/releases/latest) 下载对应安装包。在下载目录中将 `v` 设为版本号（例如 `v=1.0.4`），然后执行：

| 发行版与格式 | 本地安装命令 |
| --- | --- |
| Ubuntu / Debian (`.deb`) | `sudo apt install ./Pill-v$v-linux-$(uname -m).deb` |
| Fedora / RHEL (`.rpm`) | `sudo dnf install ./Pill-v$v-linux-$(uname -m).rpm` |
| 通用 Linux (`.AppImage`) | `chmod +x ./Pill-v$v-linux-$(uname -m).AppImage && ./Pill-v$v-linux-$(uname -m).AppImage` |

### 脚本与服务器

直接传入参数即可跳过交互确认。将常驻中枢注册为后台服务（Linux 使用 `systemd`，macOS 使用 `launchd`）：

```bash
curl --proto '=https' --tlsv1.2 -fsSL https://pill.dev/install.sh | bash -s -- --hub
```

其他非交互参数：`--desktop`（桌面应用）、`--hub-only`（仅安装中枢，不在本机运行 `pill-node`）、`--node`（将本机注册为已有中枢的常驻节点）、`--cli-only`（仅安装 `pill` CLI 与相关程序）。无头服务器参数、数据目录与升级说明见 [Install a release](README.md#install-a-release) (English)。

### iPhone、iPad 与 Android

- **iPhone 与 iPad：** 前往 [App Store](https://pill.dev/dl/ios) 下载。
- **Android：** 前往 [Google Play](https://pill.dev/dl/android) 下载，或通过 [Pill 官方 F-Droid 仓库](https://fdroid.pill.dev/) 安装（同一页面也提供直接下载的 APK，安装前请核对页面列出的指纹与 SHA-256 校验和；F-Droid 构建不含推送通知）。

iOS 与 Android 应用均为配对客户端，需先在 Mac 或 Linux 上运行中枢后再配对使用，本身不运行 `pill-node` 或智能体。

## 隐私与安全边界

- **本地优先、项目隔离：** 你的记录、会话内容、知识库、交付物与项目记忆均保存在你自己的中枢上；不同项目之间互不串用上下文，敏感密钥密封在保险库（`keys.db`）中，不进入会话记录。
- **零应用遥测：** Pill 应用内不含数据分析 SDK 或崩溃上报。
- **透明的网络边界：** 你发送给智能体的提示词与上下文会发往你所选的模型服务商；默认情况下，Pill 会检查自身与已安装引擎 CLI 的更新，并按需下载必要运行组件（如隔离 VM 镜像或云沙箱的 `pill-node`）；`pill.dev` 网站使用无 Cookie 的隐私保护统计。完整出站网络清单见 [`SECURITY.md`](SECURITY.md) (English)，安全漏洞请邮件联系 `security@pill.dev`。

## 源码构建、文档与许可

- **从源码构建：** 需 Rust（由 `rust-toolchain.toml` 锁定）与 Node.js 22.4+，步骤见 [Build from source](README.md#build-from-source) (English) 与 [Reproducible builds](pill/docs/reproducible-builds.md) (English)。
- **深入文档：** [架构说明](pill/docs/architecture.md) (English) | [完整英文 README](README.md) (English) | [安全清单 `SECURITY.md`](SECURITY.md) (English) | [最新 Releases](https://github.com/pill-tech/pill/releases/latest)
- **社区与反馈：** [Pill Discord](https://pill.dev/discord) (English) | [GitHub Issues](https://github.com/pill-tech/pill/issues)
- **开源协议：** 基于 [MIT License](LICENSE) 开源（第三方组件许可见 [`NOTICE`](NOTICE) 与 [`THIRD_PARTY_NOTICES.md`](THIRD_PARTY_NOTICES.md)）。

<!-- Source English README.md SHA: b768b7e -->
