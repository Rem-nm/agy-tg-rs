# `agy-telegram` 现有功能盘点与 Rust 重构开发框架

> 本文档记录 `agy-tg-rs` 的功能设计、单进程多 Bot 架构与合规边界。

---

## 一、现状总览（双实例运行态）

| 实例 | Systemd 服务 | Bot 账号 | 内存占用 | 核心定位 | 特殊配置 |
| :--- | :--- | :--- | :---: | :--- | :--- |
| **主力控制端** | `agy-telegram.service` | `@YourMainBot` | ~80.7 MB | 全功能运维/开发控制 | 汉化进度卡片 + 统计卡片 + 底部 4 英文按钮 + `👀` 回应 + 贴纸 + `AUTO_COMPACT=65%` |
| **极简聊天端** | `agy-telegram-chat.service` | `@YourChatBot` | ~66.0 MB | 绑定单会话日常聊天 | `TELEGRAM_HIDE_MAIN_KEYBOARD=1` + 隐藏进度/统计/中间输出 + 专属记忆 Markdown 热加载 |

- **共同安全约束**：私聊白名单锁死用户 ID `123456789`（`TELEGRAM_PRIVATE_ONLY=1`）；工作区 `/root/workspace`；`AGY_BIN=/root/.local/bin/agy`；通过 `agy-telegram.lock` 防同实例重复启动。
- **当前痛点**：两套 Node.js 运行时共占 ~147 MB；源码深度汉化魔改后无法跟上游升级；长轮询偶发 `fetch failed`；双 Bot 需维护两份 `.env` 与两个服务单元。

---

## 二、现有功能完整清单

> 标有 ⭐ 的为重点增强功能，在 Rust 重构版本中**全部保留**。

### 1. Telegram 接入与消息处理
- **长轮询客户端**（`telegram/client.js`）：`getUpdates` 持续拉取、网络错误指数退避重试、消息发送/编辑/删除、发送图片/文件/语音、`sendChatAction`（typing）。
- **⭐ 表情回应（Reaction）**：收到消息立刻调用 `setMessageReaction` 贴上 `👀`，回复完成后自动清除。
- **富媒体输入**（`telegram/media-resolver.js`）：自动下载 Photo、Document、Audio、Voice 至 `tmp/chat_<id>/`，转为路径提示交给 `agy` 读取。
- **⭐ 贴纸（Sticker）接收**：解析 Telegram Sticker（emoji、贴纸包名、静态/动态类型及缩略图）并转译注入上下文。
- **回复引用**：识别 `reply_to_message` 原文并拼入当轮 Prompt。
- **Markdown 渲染与分段**（`telegram/markdown-renderer.js`）：Markdown 转 Telegram 格式 + 按 `TELEGRAM_MAX_MESSAGE_CHARS=3900` 智能拆条不截断代码块。

### 2. `agy` CLI 双通道执行引擎
- **Stream-JSON 主通道**（`agy-runner.js`）：
  - 调用 `agy -p --output-format stream-json`（透传 `--model`、`--effort`、`--mode`、`--sandbox`、`--conversation`、`--add-dir`、`--project` 等参数）。
  - 逐行解析 NDJSON 事件流：提取 `thinking`、工具调用（Tool Call）、中间文本、最终回复、Token 用量（`input`/`output`/`thinking`/`cache_read`）与上下文占用百分比。
  - 支持 `/stop` 随时中断子进程（SIGTERM → SIGKILL）、超时控制（30 分钟）与输出体积保护（20 MB）。
  - **生成图片自动回传**（`usecases/image-detection.js`）：检测回复中产出的本地图片路径并自动以 Telegram Photo 发回。
- **PTY 交互通道**（`pty-runner.js` ⭐ 深度定制 +255 行）：
  - 通过伪终端驱动 `agy` 交互式 TUI 命令，用于那些 `--print` 模式不直接暴露的功能：`/compact`（手动/自动压缩）、`/quota`（额度查询）、`/context`（上下文分布）、`/credits`、`/diff`、`/skills`、`/mcp`、`/rewind` 等。

### 3. 会话管理、持久化与画像系统
- **会话数据库读取**（`db.js`）：直读 `~/.gemini/antigravity-cli/conversation_summaries.db`（SQLite），实现历史会话列表、搜索、恢复、标题查询。
- **本地状态文件**（`state.js`）：持久化 `updateOffset`、每聊天当前 `conversationId`、模型/参数设置、累计 Token 账本、最近一次运行统计、菜单消息 ID。
- **⭐ 会话画像与专属记忆热加载**（`domain/conversation-profiles.js`）：
  - 读取 `data/conversation-profiles.json`，按 `conversationId` 动态控制：
    - `hideProgress`（隐藏实时进度卡片）
    - `hideTelemetry`（隐藏底部 Token 统计卡片）
    - `hideIntermediate`（隐藏中间思考/过程消息）
    - `memoryFile`（每次发消息前**实时热加载**指定 `.md` 记忆文件并剔除 HTML 注释注入 Prompt）
- **串行任务队列**（`queue.js`）：单聊天最多排队 `MAX_QUEUE_SIZE=8` 条消息，防止并发写同一会话错乱。
- **自动压缩**（`usecases/compaction.js` ⭐）：上下文达到 `AGY_CLI_AUTO_COMPACT_OVERRIDE=65%` 时自动触发 `/compact`。
- **子代理轮询**（`usecases/subagent-poller.js`）：监控 `agy` 派生的子代理运行状态并在进度卡片中实时展示。

### 4. 界面、菜单与全量 47 个斜杠命令
- **⭐ 底部持久化键盘**（`keyboards.js`）：
  - 4 个英文按钮：`✨ New`、`🛑 Stop`、`📊 Quota`、`📋 Menu`；输入框提示 `向 AGY 发送消息...`。
  - 支持 `TELEGRAM_HIDE_MAIN_KEYBOARD=1` 下发 `remove_keyboard: true`（供聊天 Bot 使用）。
- **⭐ 深度汉化 UI**（`ui/screens.js`、`ui/inline-keyboards.js`、`ui/messages.js`、`domain/telemetry.js`）：
  - 实时进度卡片（展示运行耗时、当前工具调用、子代理状态、取消按钮）。
  - 回后统计卡片（模型、耗时、轮次、工具数、Token 消耗与上下文进度条）。
  - 多屏交互式内联菜单（主菜单、模型与深度、会话管理、工作区与项目、运行模式与沙箱、STT/TTS、系统工具）。
- **47 个已注册命令**（按功能分组）：
  - **会话控制**：`/new`、`/continue`、`/resume`、`/session`、`/fork`、`/rewind`、`/title`、`/autotopic`、`/compact`、`/cancel`（及 `🛑 Stop`）
  - **模型与执行参数**：`/model`、`/effort`、`/mode`、`/sandbox`、`/orchestrator`、`/agent`、`/agents`、`/output_format`、`/json_schema`、`/print_timeout`、`/verbose`、`/disable_slash_commands`、`/savedefault`
  - **工作区与扩展**：`/workspace`、`/project`、`/new_project`、`/add_dir`、`/skills`、`/mcp`、`/plugins`、`/diff`、`/learn`、`/btw`
  - **监控与统计**：`/status`、`/quota`、`/context`、`/tokens`、`/usage`、`/credits`
  - **通用与维护**：`/menu`、`/help`、`/cli_help`、`/agy`、`/agy_confirm`、`/log_file`、`/changelog`、`/version`、`/update`、`/restart`

### 5. 语音模块（当前关闭）
- **STT**（`stt/stt-service.js`）：支持 Whisper / AGY / Gemini 语音转文字（当前 `STT_PROVIDER=none`）。
- **TTS**（`tts/tts-service.js`）：支持 Edge-TTS 语音回复（当前 `TTS_MODE=off`）。

---

## 三、Rust 重构开发框架设计（`agy-tg-rs`）

### 1. 核心架构目标
1. **单二进制多 Bot 托管**：一个进程同时运行 `@YourMainBot` 与 `@YourChatBot`（每个 Bot 独立 Tokio Task、独立状态文件、独立配置），总内存目标 **`10 ~ 18 MB`**（较当前 147 MB 下降 ~90%）。
2. **原生高可靠网络层**：`reqwest`（`rustls-tls` + HTTP/2 连接池 + 明确区分 `getUpdates` 长连接超时与普通 API 短超时 + 抖动退避），根治 Node `fetch failed`。
3. **配置与数据无缝兼容**：直接沿用现有 `conversation-profiles.json`、记忆 `.md` 文件和 `conversation_summaries.db`，切换时零数据迁移成本；原 `legacy agy-telegram/` 保持完整备份可一键回滚。
4. **模块化裁剪**：将极少使用的 STT/TTS 设为 Cargo 可选 feature（默认不编译），保持二进制精简（~6–10 MB）。

### 2. 系统分层架构图

```mermaid
flowchart TD
    subgraph TG["Telegram 多 Bot 接入层 (Tokio Tasks)"]
        B1["Bot 1: @YourMainBot\n全功能汉化模式"]
        B2["Bot 2: @YourChatBot\n极简静默聊天模式"]
    end

    subgraph Core["核心调度与领域层"]
        Auth["白名单鉴权 + 速率/去重"]
        Router["Router: 命令 / 回调 / 消息 / 媒体 / 贴纸"]
        Queue["Per-Chat 有界串行队列 (mpsc)"]
        Profile["ConversationProfile 热加载器\n(静默开关 + 记忆 Markdown)"]
        State["StateStore (原子写 JSON)"]
        UI["UI 渲染层 (汉化卡片 / Inline 菜单 / HTML 渲染)"]
    end

    subgraph Engine["AGY 执行引擎层"]
        Stream["StreamRunner\nagy -p --output-format stream-json"]
        Pty["PtyRunner (portable-pty)\n/compact /quota /context 等"]
        SubPoller["SubagentPoller\n监听 transcript / 子代理状态"]
        AgyDB["AgyDbReader (rusqlite 只读)\nconversation_summaries.db"]
    end

    B1 --> Auth
    B2 --> Auth
    Auth --> Router
    Router --> Queue
    Router --> UI
    Queue --> Profile
    Queue --> Stream
    Router --> Pty
    Stream --> SubPoller
    Stream --> UI
    Router --> AgyDB
    Queue --> State
```

### 3. 推荐 Crate 技术栈

| 职责 | 推荐 Crate | 选型理由 |
| :--- | :--- | :--- |
| 异步运行时 | `tokio` (`rt-multi-thread`, `process`, `signal`, `sync`, `time`) | 工业标准，原生支持异步子进程流式读取与优雅停机 |
| HTTP / TG API | `reqwest` (`rustls-tls`, `json`, `multipart`, `stream`) | 零 OpenSSL 依赖、静态编译友好、内置连接池与代理支持 |
| 序列化与配置 | `serde`, `serde_json`, `toml`, `dotenvy` | 类型安全解析 NDJSON 流、状态文件与多 Bot 配置 |
| SQLite 只读 | `rusqlite` (`bundled`) | 直接读取 `conversation_summaries.db`，不依赖系统库 |
| 伪终端 PTY | `portable-pty` | 纯跨平台 Rust PTY 驱动 `/compact`、`/quota` 等交互命令 |
| Markdown 渲染 | `pulldown-cmark` + 自写 Telegram **HTML** 渲染器 | **比 MarkdownV2 稳定得多**（只需转义 `& < >`，彻底告别符号转义报错） |
| 日志与诊断 | `tracing`, `tracing-subscriber` | 结构化日志直接接入 `journald`，自带每 Bot / 每请求 span |
| 错误处理 | `anyhow`, `thiserror` | 业务层简洁传播 + 领域层精确错误分类 |
| 单实例锁 | `fs2` (`FileExt::try_lock_exclusive`) | 内核级 flock 文件锁，进程崩溃自动释放不残留死锁 |
| 可选语音 | `feature = "voice"`（调用本地 `whisper` / `edge-tts` CLI） | 默认关闭，不增加核心二进制体积 |

### 4. Cargo 项目目录结构

- **源码仓库目录**：`agy-tg-rs/`（标准 Cargo 二进制工程，支持 `./install.sh` 与 `agy-tg-rs init` 引导部署）。
- **部署与验收红线**：整个开发与验收阶段**完全不触碰现役 `legacy agy-telegram/` 及两个生产 systemd 服务**；待全部功能验收通过后，再将编译产物与配置正式部署至 `/opt/agy-tg-rs/` 并切服（旧版保留作为回滚备份）。

```text
agy-tg-rs/
├── ARCHITECTURE.md              # 本设计文档同步副本（便于网页版共享查阅）
├── Cargo.toml
├── config.example.toml          # 多 Bot 声明式配置模板（Token 仍从 chmod 600 env 读取）
└── src/
    ├── main.rs                  # 启动入口：加载配置、flock 锁、并发拉起多 Bot、处理 SIGTERM
    ├── config.rs                # MultiBotConfig / BotSpec / AgyDefaults
    ├── state.rs                 # SessionState + 原子写盘（写 .tmp 后 rename）
    ├── profiles.rs              # conversation-profiles.json & memoryFile 热加载（剥离 HTML 注释）
    ├── telegram/
    │   ├── mod.rs
    │   ├── client.rs            # Telegram Bot API 封装（含 setMessageReaction / 重试策略）
    │   ├── types.rs             # Update / Message / Sticker / Photo / CallbackQuery 精简结构
    │   ├── media.rs             # 媒体下载、贴纸转译、生成图片检测
    │   └── render.rs            # Markdown -> Telegram HTML 渲染器 + 3900 字智能分段
    ├── agy/
    │   ├── mod.rs
    │   ├── stream_runner.rs     # `agy -p --output-format stream-json` 异步执行与 NDJSON 事件流
    │   ├── pty_runner.rs        # portable-pty 封装（/compact、/quota、/context 等）
    │   ├── db.rs                # conversation_summaries.db 只读查询
    │   └── subagent.rs          # 子代理进度轮询
    ├── router/
    │   ├── mod.rs
    │   ├── auth.rs              # 用户 ID 白名单 + 私聊校验
    │   ├── queue.rs             # 每 chat 串行任务队列 + CancellationToken (/stop)
    │   ├── commands.rs          # 斜杠命令分发
    │   ├── callbacks.rs         # Inline 按钮回调路由
    │   └── job.rs               # 完整一轮对话编排（👀回应 -> 记忆注入 -> 进度卡 -> 回复 -> 统计卡）
    └── ui/
        ├── mod.rs
        ├── keyboards.rs         # 底部 4 按钮 / 隐藏键盘 & Inline 菜单构建
        ├── cards.rs             # 汉化进度卡片 & 统计卡片模板
        └── screens.rs           # /menu /status /quota /session 等多屏文案
```

### 5. 核心抽象草图

```rust
/// 统一单次 AGY 执行过程中向 UI 层推送的事件
pub enum AgyEvent {
    SessionBound { conversation_id: String, title: Option<String> },
    ThinkingDelta(String),
    ToolStarted { name: String, summary: Option<String> },
    ToolFinished { name: String, ok: bool },
    SubagentUpdate { active: usize, summary: String },
    AssistantText(String),
    Completed(RunTelemetry),
    Failed(String),
}

/// 单个 Bot 实例配置（一个进程可并发跑 N 个）
pub struct BotInstanceConfig {
    pub id: String,                     // "main" | "chat"
    pub token_env: String,              // 从 chmod 600 文件读取，不落明文到 config.toml
    pub allowed_user_ids: Vec<i64>,
    pub private_only: bool,
    pub hide_main_keyboard: bool,
    pub telemetry_post_prompt: bool,
    pub default_model: String,
    pub default_effort: String,
    pub auto_compact_pct: Option<u8>,   // 例如 Some(65)
    pub state_file: PathBuf,
    pub temp_dir: PathBuf,
}
```

---

## 四、分阶段实施路线图（供后续决策）

| 阶段 | 交付内容 | 验证标准 |
| :--- | :--- | :--- |
| **Phase 1：最小可用内核（MVP）** | 多 Bot 启动框架、白名单、`👀` 回应、文本/图片/贴纸接入、`StreamRunner`、`conversation-profiles` 热加载、底部 4 按钮、`/new` `/stop` `/model` `/session` `/status`、HTML 渲染分段 | 能在测试会话完整对话、发图、发贴纸、静默聊天 Bot 记忆热加载生效 |
| **Phase 2：完整菜单与 PTY 能力** | 全套汉化进度卡片 + 统计卡片、Inline 多屏 `/menu`、`db.rs` 历史会话浏览、`PtyRunner`（`/quota` `/context` `/compact` 自动压缩）、生成图片自动回传、子代理轮询 | 覆盖你日常 95%+ 使用场景，与原版交互体验一致 |
| **Phase 3：双 Bot 合体灰度切换** | 并入剩余常用命令、切换单 systemd 服务（`agy-tg-rs.service`）、停用旧双 Node 服务（保留 `legacy agy-telegram/` 随时可回切） | 稳定运行 48 小时无掉线，总内存从 `147 MB` 降至 `~15 MB` |

---

## 五、已确认的设计决策（v1.1 落地规范）

架构约束已按以下规范实现：

### 1. 命令分层：核心常用优先 + 低频入待开发池
- **Phase 1–2 首批实现（高频核心 ~18 个）**：
  - 底部快捷按钮：`✨ New`、`🛑 Stop`、`📊 Quota`、`📋 Menu`（及 `hide_main_keyboard` 隐藏模式）
  - 会话管理：`/new`、`/resume`、`/continue`、`/session`、`/title`、`/compact`、`/cancel`
  - 模型与模式：`/model`、`/effort`、`/mode`、`/sandbox`、`/workspace`、`/savedefault`
  - 状态与常用：`/menu`、`/status`、`/quota`、`/context`、`/usage`（或 `/tokens`）、`/help`、`/restart`
- **待开发池（Backlog，后续按需增量补齐）**：
  - 进阶命令：`/fork`、`/rewind`、`/btw`、`/diff`、`/skills`、`/mcp`、`/plugins`、`/orchestrator`、`/agent`、`/agents`、`/project`、`/new_project`、`/add_dir`、`/autotopic`、`/learn`、`/credits`
  - 极少用底层参数：`/output_format`、`/json_schema`、`/print_timeout`、`/verbose`、`/disable_slash_commands`、`/log_file`、`/cli_help`、`/agy`、`/agy_confirm`、`/changelog`、`/version`、`/update`

### 2. 语音模块（STT / TTS）：先裁剪，预留插槽
- 首批**完全不编译语音功能**，保持二进制最小、零多余依赖；
- 在 `src/router/job.rs` 预留媒体输入钩子与 Cargo `feature = "voice"`，以后要加语音转文字/语音回复时直接插入模块，不改主流程。

### 3. 单进程多 Bot + 无限扩展新 Bot（`[[bots]]` 配置驱动）
- **1 个 `agy-tg-rs.service` 进程**同时驱动所有 Bot，内部每个 Bot 拥有完全隔离的 `BotRuntime`（独立 Tokio Task、独立 Telegram Client、独立 `state.json`、独立 `tmp/` 目录、独立权限与 UI 开关）。
- **以后新增第 3 个、第 4 个 Bot 零代码改动**：只需在 `config.toml` 里追加一段 `[[bots]]` 并配置对应 Token 环境变量即可：
  ```toml
  # 通用默认配置
  [defaults]
  agy_bin = "/root/.local/bin/agy"
  workspace = "/root/workspace"
  agy_db_path = "/root/.gemini/antigravity-cli/conversation_summaries.db"
  profiles_file = "/opt/agy-tg-rs/data/conversation-profiles.json"

  [[bots]]
  id = "main"                       # @YourMainBot
  token_env = "TG_TOKEN_MAIN"
  allowed_user_ids = [123456789]
  hide_main_keyboard = false
  telemetry_post_prompt = true
  default_model = "gemini-4-neon-medium"
  default_effort = "medium"
  auto_compact_pct = 65
  state_file = "/opt/agy-tg-rs/data/state-main.json"

  [[bots]]
  id = "chat"                       # @YourChatBot
  token_env = "TG_TOKEN_CHAT"
  allowed_user_ids = [123456789]
  hide_main_keyboard = true
  telemetry_post_prompt = false
  default_model = "gemini-4-neon-low"
  default_effort = "low"
  state_file = "/opt/agy-tg-rs/data/state-chat.json"

  # 以后想加第 3 个 Bot（比如专门盯监控/写代码/纯翻译），直接再复制一段 [[bots]] 即可
  ```

### 4. 执行通道策略（正式接口优先 + 伪终端按需兜底）
- **正式接口通道**（`agy -p --output-format stream-json` + 直读 SQLite）：负责所有对话、发图、贴纸、会话列表/切换、取消任务——最快最稳；
- **模拟终端通道**（`portable-pty` 独立封装）：仅用于 `agy` 尚未提供正式非交互接口的少数命令（`/quota` 查额度、`/compact` 压缩、`/context` 上下文详情）；未来 `agy` 一旦补充原生命令接口，直接替换该模块即可。

---

## 六、Google 合规与安全红线（不可逾越）

整个 `agy-tg-rs` 的设计与实现必须严格遵守 Google / Antigravity 服务条款，设立以下硬性红线：

1. **只走官方公开 CLI 通道，绝不逆向或伪造调用**
   - 仅通过官方 `/root/.local/bin/agy` 标准命令行接口（`-p --output-format stream-json` 等）与本地只读元数据交互；
   - **严禁**提取、复用 OAuth Token/Cookie 去直连 Google 内部私有接口；**严禁**修改/Hook `agy` 二进制或绕过任何权限、速率与沙箱限制。
2. **严格个人单一账号使用，严禁绕过配额与对外共享**
   - 多 Bot（`[[bots]]`）仅作为**你本人单一 `agy` 登录态**的不同场景聊天入口，强制锁死仅本人 Telegram ID（`123456789`）私聊访问，**严禁**公开给第三方、做多人共用或 API 转卖；
   - **严禁**设计多账号轮询池（Account Pool）、自动切号规避用量限制或高频并发刷量；代码层内置**单进程全局并发上限 + 每聊天串行队列**，保持正常人类交互节奏。
3. **不刷接口、不做无意义高频轮询**
   - `/quota`、`/context` 等仅在用户主动触发时执行，不设后台高频定时轮询；子代理状态轮询只读本地 transcript 文件，不向 Google 发起额外网络请求。
4. **凭据隔离与日志脱敏**
   - Telegram Bot Token 统一从 `chmod 600` 独立凭据文件注入，**绝不**写入源码目录、配置文件或打印到日志中。
