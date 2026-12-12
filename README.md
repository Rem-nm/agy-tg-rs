# agy-tg-rs

> 面向 **Antigravity CLI (`agy`)** 的轻量级、单进程多 Bot **Rust** Telegram 桥接服务。

单进程同时托管 1 个或多个 Telegram Bot，**常驻内存仅 ~8 MB**（对比多进程 Node.js 方案约 ~150 MB 下降 **94%**），内建 **两级模型→推理深度菜单**、**极简聊天 / 正常模式一键切换**、**可视化专属记忆管理**、**原生 `/quota` 秒查配额**、**中文美化 `/context` & `/compact`** 以及 **交互式首次安装引导向导 `agy-tg-rs init`**。

---

## 核心特性

- **极低资源占用 + 单二进制零运行时依赖**：单文件 Rust 二进制（~9 MB，内置 Rustls 与 SQLite），无需 Node.js / Python 运行时，双 Bot 合并运行常驻内存约 **7–11 MB**。
- **单进程可扩展多 Bot**：一份 `config.toml` 用多个 `[[bots]]` 声明不同场景的 Bot（如全功能运维端 + 极简聊天端），新增第 3 个 / 第 4 个 Bot 只需追加配置并注入环境变量，**零代码改动**。
- **8 种常用语言开箱支持（`zh` / `en` / `ja` / `ko` / `de` / `fr` / `es` / `ru`）**：
  - `agy-tg-rs init` 第一步即提供 **简体中文 / English / 日本語 / 한국어 / Deutsch / Français / Español / Русский** 语言选择，全流程向导与配置文件自动适配所选语言；
  - Telegram 运行期支持通过主菜单 `🌐 语言` 按钮或 `/lang [zh|en|ja|ko|de|fr|es|ru]` 随时实时切换界面语言，也支持在 `[[bots]]` 中为不同 Bot 单独指定默认语言。
- **开箱即用的交互式安装引导（`agy-tg-rs init`）**：
  - 自动探测本机 `agy` 路径、工作区与会话数据库；
  - 内置 `@BotFather` / `@userinfobot` 新手教程，**无回显输入 Token 并实时调 Telegram `getMe` 验真**；
  - 自动生成 `chmod 600` 的 `secrets.env` 与零明文 Token 的 `config.toml`，并支持一键安装启用 `systemd` 服务。
- **全中文化交互体验**：
  - **两级模型选择菜单**：第 1 级选 6 个基础模型系列（Gemini 4 Neon / Carbon / Hydrogen / Orchestrator / Claude Opus 5.5 / Claude Sonnet 5.5）→ 第 2 级选推理深度/版本，自动同步 `model` 与 `effort`；
  - **极简模式（聊天）↔ 正常模式一键切换**：`/minimal` 或菜单按钮实时隐藏/恢复底部 4 按钮、进度卡片、过程输出与统计卡片；
  - **专属记忆可视化管理**：`/memory` 或菜单「📝 专属记忆」一键挂载已有 `.md` 记忆、一键新建中文模板、支持 `/memory add <内容>` 即时热加载写入；
  - **原生 `/quota` 配额卡片**：直接调用官方 `agy usage --json` 秒级展示进度条与重置时间；
  - **中文美化 `/context` & `/compact`**：自动剥离终端点阵图与动画帧，呈现移动端友好的进度条与分类明细卡片；
  - **完整多媒体与实时反馈**：收到消息自动回应 `👀`（回完自动清除）、支持图片/文件/Telegram 贴纸输入、自动回传生成的本地图片（排除输入图防回传）与 24 小时临时文件定时清理；
  - **严格合规与高可靠**：仅调用官方 `agy` CLI，强制私聊白名单与全局并发上限、单聊天严格串行队列、`/stop` 毫秒级内联中断（含 PTY 实时取消）、`reqwest` `without_url()` 防 Token 日志泄露、SIGTERM 优雅排空防孤儿进程。

---

## 快速开始（安装 + 引导教程）

### 前置条件

1. Linux 服务器 / VPS（Debian / Ubuntu 等），已安装并登录官方 Antigravity CLI：
   ```bash
   agy --help && agy usage
   ```
2. 准备好你的 Telegram Bot Token（在 Telegram 找 `@BotFather` 发送 `/newbot` 获取）和个人 Telegram User ID（找 `@userinfobot` 发送任意消息获取纯数字 ID）。

### 方式 1：一键安装并自动进入初始化向导（推荐）

从源码克隆后直接运行 `./install.sh`（自动编译安装 `/usr/local/bin/agy-tg-rs` 并拉起交互式引导）：

```bash
git clone https://github.com/Rem-nm/agy-tg-rs.git
cd agy-tg-rs
./install.sh
```

> 或直接一行远端安装（自动优先拉取预编译 Release，若暂无则自动源码编译并进入交互式引导）：
> ```bash
> curl -fsSL https://raw.githubusercontent.com/Rem-nm/agy-tg-rs/main/install.sh | bash
> ```

### 方式 2：手动编译与初始化

要求 Rust **1.89+**（`rustup default stable`）：

```bash
cargo build --release
sudo install -m 0755 target/release/agy-tg-rs /usr/local/bin/agy-tg-rs

# 启动交互式初始化引导（支持单 Bot 或循环添加多个 Bot）
agy-tg-rs init --dir /opt/agy-tg-rs
```

`agy-tg-rs init` 会按 4 个步骤引导你完成全部配置：
1. 自动探测本机 `agy` 路径、工作区与会话库；
2. 无回显输入 Bot Token 并在线调 `getMe` 验真、填写白名单 User ID、选择默认界面模式与默认模型（可循环继续添加第 2、第 3 个 Bot）；
3. 自动生成 `chmod 600` 的 `/opt/agy-tg-rs/secrets.env` 与 `/opt/agy-tg-rs/config.toml`（配置文件绝不含明文 Token）并执行 `--check` 自检；
4. 可选生成并一键启用 `systemd` 开机自启服务（`agy-tg-rs.service`）。

---

## 常用命令速查

| 命令 | 说明 |
| --- | --- |
| `/menu` (`/start`) | 打开中文交互控制面板 |
| `/new` | 开启全新会话 |
| `/stop` (`/cancel`) | 立即中止当前任务或 `/compact` 并清空排队 |
| `/model` | 打开两级菜单（模型系列 → 推理深度/版本） |
| `/minimal [on\|off]` | 一键切换极简聊天模式 / 正常模式 |
| `/memory [add\|set\|show\|off]` | 打开专属记忆面板，或直接追加/查看/卸下记忆 |
| `/lang [zh\|en\|ja\|ko\|de\|fr\|es\|ru]` | 切换 8 种界面语言（中/英/日/韩/德/法/西/俄） |
| `/session` (`/sessions`) | 浏览并点击切换最近历史会话 |
| `/resume <ID或关键词>` · `/continue` | 恢复指定或最近一次会话 |
| `/quota` | 调用官方 `agy usage --json` 秒查当前账号配额 |
| `/context` · `/compact` | 查看美化版上下文占用卡片 / 压缩当前会话上下文 |
| `/mode` · `/sandbox` · `/workspace` · `/title` | 执行模式 / 沙箱 / 工作区 / 会话显示标题 |
| `/status` (`/usage`) · `/help` | 运行状态、累计 Token 统计与帮助 |

底部快捷按钮（正常模式下持久显示）：`✨ New` · `🛑 Stop` · `📊 Quota` · `📋 Menu`

---

## 后续扩展新 Bot（多 Bot 合并单进程）

### 方式 A：交互式一键追加（推荐）

无需手改 TOML，直接运行一条命令即可向现有配置安全追加第 2 / 第 3 个 Bot（自动继承白名单 ID、无回显 Token 在线验真、自动留 `.bak` 备份、自检不通过自动回滚、并提示一键重启服务）：

```bash
agy-tg-rs add-bot --dir /opt/agy-tg-rs
```

### 方式 B：手动编辑配置

也可以直接在 `config.toml` 末尾追加一段 `[[bots]]`：

```toml
[[bots]]
id = "ops"
name = "运维助手 (@YourOpsBot)"
token_env = "TG_TOKEN_OPS"
allowed_user_ids = [123456789]
private_only = true
state_file = "/opt/agy-tg-rs/data/state-ops.json"
temp_dir = "/opt/agy-tg-rs/tmp/ops"
hide_main_keyboard = false
telemetry_post_prompt = true
default_model = "gemini-4-neon-medium"
default_effort = "medium"
default_mode = "accept-edits"
default_sandbox = false
auto_compact_pct = 65
```

然后在 `chmod 600` 的 `secrets.env` 中追加一行 `TG_TOKEN_OPS=...`，执行配置自检并重启服务即可：

```bash
agy-tg-rs --config /opt/agy-tg-rs/config.toml --env-file /opt/agy-tg-rs/secrets.env --check
sudo systemctl restart agy-tg-rs
```

---

## 合规与安全设计

- **仅调用本机官方 `agy` CLI**：不提取、解析或复用任何 OAuth Token，不绕过官方鉴权或配额限制。
- **个人单账号安全边界**：强制配置非空 `allowed_user_ids` 白名单与默认 `private_only = true` 仅私聊访问，全局 `global_max_concurrency = 2` 限流，无后台配额轮询。
- **零明文凭据泄露**：Token 仅存于 `chmod 600` 环境变量文件，日志与错误回显均通过 `reqwest::Error::without_url()` + Token 脱敏过滤。

---

## 开发与测试

```bash
cargo clippy --all-targets -- -D warnings
cargo test
cargo build --release
```

更多架构细节见 [ARCHITECTURE.md](./ARCHITECTURE.md)。

## License

[MIT](./LICENSE)
