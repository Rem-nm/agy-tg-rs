<div align="center">

# agy-tg-rs

**面向 Antigravity CLI (`agy`) 的轻量级、单进程多 Bot Rust Telegram 桥接服务**

[English](../README.md) | **简体中文** | [日本語](README.ja.md) | [한국어](README.ko.md) | [Deutsch](README.de.md) | [Français](README.fr.md) | [Español](README.es.md) | [Русский](README.ru.md)

[![CI](https://github.com/Rem-nm/agy-tg-rs/actions/workflows/ci.yml/badge.svg)](https://github.com/Rem-nm/agy-tg-rs/actions/workflows/ci.yml)
[![Release](https://img.shields.io/github/v/release/Rem-nm/agy-tg-rs)](https://github.com/Rem-nm/agy-tg-rs/releases)
[![License: MIT](https://img.shields.io/badge/License-MIT-blue.svg)](../LICENSE)

</div>

---

单进程同时托管 1 个或多个 Telegram Bot，**常驻内存仅 ~6–9 MB**（对比多进程 Node.js 方案约 ~150 MB 下降 **95%**），内建 **两级模型→推理深度菜单**、**极简聊天 / 正常模式一键切换**、**可视化专属记忆管理**、**原生 `/quota` 秒查配额**、**美化版 `/context` & `/compact`** 以及 **8 语言交互式安装/追加向导（`agy-tg-rs init` / `add-bot`）**。

## 核心特性

- **极低资源占用 + 单二进制零运行时依赖**：单文件 Rust 二进制（~9 MB，内置 Rustls 与 SQLite），无需 Node.js / Python 运行时，双 Bot 合并运行常驻内存约 **6–9 MB**。
- **单进程可扩展多 Bot**：一份 `config.toml` 用多个 `[[bots]]` 声明不同场景的 Bot（如全功能运维端 + 极简聊天端），后期运行 `agy-tg-rs add-bot` 即可交互式安全追加，**零代码改动**。
- **8 种常用语言开箱支持（`en` / `zh` / `ja` / `ko` / `de` / `fr` / `es` / `ru`）**：
  - `agy-tg-rs init` 第 0 步即提供 8 语言选择，全流程向导与配置文件自动适配；
  - Telegram 运行期可通过主菜单 `🌐 语言` 或 `/lang` 随时实时切换，并自动刷新 `/` 命令菜单。
- **开箱即用的交互式引导（`agy-tg-rs init` & `add-bot`）**：
  - 自动探测本机 `agy` 路径、工作区与会话数据库；
  - 内置 `@BotFather` / `@userinfobot` 新手教程，**无回显输入 Token 并实时调 Telegram `getMe` 验真**；
  - 原子 `chmod 600` 生成 `secrets.env` 与零明文 Token 的 `config.toml`，并支持一键安装启用 `systemd` 服务。
- **完整高效的交互体验**：
  - **两级模型→推理深度菜单**：6 个基础模型系列 → 推理深度/版本，自动同步 `model` 与 `effort`。
  - **极简模式（聊天）↔ 正常模式一键切换**：`/minimal` 或菜单按钮实时隐藏/恢复底部 4 按钮、进度卡片、过程输出与统计卡片。
  - **专属记忆可视化管理（`/memory`）**：挂载已有 `.md`、一键建模板或 `/memory add <内容>` 即时热加载。
  - **原生 `/quota` + 美化 `/context` & `/compact`**：直调 `agy usage --json` 秒查配额，自动剥离终端点阵与旋转帧呈现清晰卡片。
  - **多媒体与实时反馈**：自动回应 `👀`（回完清除）、支持图片/文件/贴纸输入、自动回传生成图片（排除输入图）与 24 小时临时文件清理。
- **严格合规与高可靠**：
  - 仅调用官方 `agy` CLI，不触碰 OAuth Token；强制私聊白名单、全局并发上限、单聊天 FIFO 队列、进程组清理（防 `/stop`/超时/SIGTERM 遗留子进程）与 `without_url()` 日志防泄露。

---

## 快速开始

### 前置条件

1. Linux 服务器 / VPS（Debian / Ubuntu 等），已安装并登录官方 Antigravity CLI：
   ```bash
   agy --help && agy usage
   ```
2. 准备好 Telegram Bot Token（找 `@BotFather` 发送 `/newbot`）和个人数字 User ID（找 `@userinfobot`）。

### 方式 1：一键安装并自动进入引导（推荐）

自动优先拉取 `linux-x86_64` 预编译 Release（其他架构自动回退源码编译），安装后直接启动 `agy-tg-rs init`：

```bash
curl -fsSL https://raw.githubusercontent.com/Rem-nm/agy-tg-rs/main/install.sh | bash
```

或本地克隆安装：

```bash
git clone https://github.com/Rem-nm/agy-tg-rs.git
cd agy-tg-rs
./install.sh
```

### 方式 2：手动编译与初始化

要求 Rust **1.89+**（`rustup default stable`）：

```bash
cargo build --release
sudo install -m 0755 target/release/agy-tg-rs /usr/local/bin/agy-tg-rs

agy-tg-rs init --dir /opt/agy-tg-rs
```

---

## 常用命令速查

| 命令 | 说明 |
| --- | --- |
| `/menu` (`/start`) | 打开交互控制面板 |
| `/new` | 开启全新会话 |
| `/stop` (`/cancel`) | 立即中止当前任务或 `/compact` 并清空排队 |
| `/model` | 打开两级菜单（模型系列 → 推理深度/版本） |
| `/minimal [on\|off]` | 一键切换极简聊天模式 / 正常模式 |
| `/memory [add\|set\|show\|off]` | 管理专属记忆（挂载/新建/追加/卸下） |
| `/lang [en\|zh\|ja\|ko\|de\|fr\|es\|ru]` | 实时切换 8 种界面语言 |
| `/session` (`/sessions`) | 浏览并点击切换最近历史会话 |
| `/resume <ID或关键词>` · `/continue` | 恢复指定或最近一次会话 |
| `/quota` | 调用官方 `agy usage --json` 秒查配额 |
| `/context` · `/compact` | 查看美化上下文占用卡片 / 压缩当前会话 |
| `/mode` · `/sandbox` · `/workspace` · `/title` | 执行模式 / 沙箱 / 工作区 / 会话标题 |
| `/status` (`/usage`) · `/help` | 运行状态、累计 Token 统计与帮助 |

底部快捷按钮（正常模式下持久显示）：`✨ New` · `🛑 Stop` · `📊 Quota` · `📋 Menu`

---

## 后期追加更多 Bot（单进程多 Bot）

### 方式 A：交互式一键追加（推荐）

自动备份 `.bak`、校验防重、失败自动回滚并提示一键重启服务：

```bash
agy-tg-rs add-bot --dir /opt/agy-tg-rs
```

### 方式 B：手动编辑配置

在 `config.toml` 追加 `[[bots]]` 并在 `chmod 600` 的 `secrets.env` 中添加对应环境变量后，执行自检并重启：

```bash
agy-tg-rs --config /opt/agy-tg-rs/config.toml --env-file /opt/agy-tg-rs/secrets.env --check
sudo systemctl restart agy-tg-rs
```

---

## 开发与测试

```bash
cargo clippy --all-targets -- -D warnings
cargo test
cargo build --release
```

更多架构细节见 [ARCHITECTURE.md](../ARCHITECTURE.md)。

## License

[MIT](../LICENSE)
