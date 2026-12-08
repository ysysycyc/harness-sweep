<div align="center">

<img src="docs/logo.svg" width="96" alt="Harness铲屎官">

# Harness铲屎官 (HarnessSweep)

### 帮你的 AI Coding Agent 清扫会话、附件与数据库碎片。

**单文件 CLI 启动 + 本地内嵌网页端，零桌面框架负担。**<br>
精准拆解每个会话与 Subagent 占用了多少截图、日志、临时产物和 SQLite 碎片。<br>
想瘦身就只清附件与碎片，想彻底腾空间就离线级联清空整条会话。

[![Release](https://img.shields.io/github/v/release/ysysycyc/harness-sweep?label=release&color=61AFEF)](https://github.com/ysysycyc/harness-sweep/releases/latest) [![Stars](https://img.shields.io/github/stars/ysysycyc/harness-sweep?style=flat&color=E5C07B)](https://github.com/ysysycyc/harness-sweep/stargazers) ![Rust](https://img.shields.io/badge/Rust-1.84+-E06C75?style=flat&logo=rust&logoColor=white) [![License](https://img.shields.io/badge/license-MIT-98C379?style=flat)](LICENSE)<br>
![macOS](https://img.shields.io/badge/macOS-282C34?logo=apple&logoColor=white) ![Windows](https://img.shields.io/badge/Windows-0078D4?logo=windows&logoColor=white) ![Linux](https://img.shields.io/badge/Linux-E5C07B?logo=linux&logoColor=black)

**[下载 Release](https://github.com/ysysycyc/harness-sweep/releases/latest)** &nbsp;·&nbsp; **[问题反馈](https://github.com/ysysycyc/harness-sweep/issues)** &nbsp;·&nbsp; **简体中文** &nbsp;·&nbsp; **[English](README.en.md)**

<br>

<img src="docs/screenshot-dark.png" width="900" alt="Harness铲屎官 深色主题界面（One Dark Vivid Islands）">

</div>

<br>

## 为什么需要 Harness铲屎官？

日常高频使用 Antigravity、Codex、Claude Code 等 AI 编程 Harness 后，本地磁盘很快就会被悄悄吃掉几个 GB：

- **体积大头藏得极深**：单条会话的 `.system_generated` 日志、截图/GIF、`scratch/` 临时脚本、`.tmp/git-*` 上万个临时克隆目录，以及 32KB 大页 SQLite 内部页碎片，UI 里完全看不到。
- **直接删目录很容易踩坑**：删会话漏删摘要库会留“幽灵会话”；在应用运行时直接写 WAL 模式 SQLite 极易锁库或损坏（Windows 下更是强制文件锁直接报错）；一不小心还可能误删顶级用户项目目录。
- **往往只想“瘦身”，不想丢对话**：大部分时候你只想保留对话记录，把几百 MB 的截图、工具输出日志和数据库碎片清掉即可。

**Harness铲屎官** 把这些脏活封装成一个 **< 5 MB 的单文件可执行程序**：终端敲一行命令，自动起一个仅监听 `127.0.0.1` 的本地服务并在浏览器打开可视化界面（也可纯终端 `scan` 输出报告）。

---

## 支持的 Harness

| Harness | 状态 | 扫描与清理范围 | 强制受保护内容（绝不触碰） |
| :--- | :---: | :--- | :--- |
| **Antigravity** | 已支持 | 会话 `.db`（含碎片估算 & 离线 `VACUUM`）、父子 Subagent 树、`brain/<id>/`（系统日志、会话 Scratch、图片/GIF 媒体、文档产物、浏览器沙箱）、孤儿目录与索引同步 | 顶级 `~/.gemini/antigravity/scratch/` 用户项目目录、运行中会话 |
| **Codex** | 已支持 | `state_*.sqlite` 线程树、`sessions/` & `archived_sessions/` 压缩 rollout、`thread_history_*.sqlite`、`logs_*.sqlite` 日志清空与 `VACUUM`、`.tmp/`（海量 `git-*` 聚合清理）、无主附件 | `config.toml`、`AGENTS.md`、`skills/`、`plugins/`、`rules/`、`computer-use/`、`memories` |
| **Claude** | 已支持 | `projects/*/*.jsonl` 会话与 `subagents/` 树、`sessions-index.json` 索引同步、`file-history/`、`session-env/`、`paste-cache/`、`debug/`、`shell-snapshots/`、`cache/`、`telemetry/`、`backups/` | `settings.json`、`skills/`、`plugins/`、`ssh/`、`projects/*/memory/`（长期记忆） |
| **WorkBuddy** | 已支持 | `workbuddy.db` 会话（含 UI 软删除残留识别）、`projects/*/*.jsonl`、`file-rollback.ndjson`、`tool-results/`、`file-history/`、`workspace/sessions/`、`logs/`、`cache/`、`traces/`、`clipboard-images/` | `binaries/`、`plugins/`、`app/`、`blobs/`、`connectors-marketplace*`、`skills/`、`~/WorkBuddy/` 工作区 |
| **DeepSeek** | 已支持 | `~/.dsh/sessions/` 会话目录与附件、`storages/session_projcache/` 投影缓存（含孤儿缓存检测）、`storages/workspace.json` 归档/置顶读取与原子同步清理 | `.credentials.yaml`、`.anonymous-user-id`、`profiles/`、`workspace.json` |

---

## 快速开始

### 方式一 · 直接下载预编译 Release（推荐）

前往 **[GitHub Releases](https://github.com/ysysycyc/harness-sweep/releases/latest)** 下载对应平台压缩包，解压即用，零依赖：

**macOS (Apple Silicon)**
```sh
curl -fsSL https://github.com/ysysycyc/harness-sweep/releases/latest/download/harness-sweep-macos-arm64.tar.gz | tar -xz
./harness-sweep
```

**macOS (Intel)**
```sh
curl -fsSL https://github.com/ysysycyc/harness-sweep/releases/latest/download/harness-sweep-macos-x64.tar.gz | tar -xz
./harness-sweep
```

**Linux (x64)**
```sh
curl -fsSL https://github.com/ysysycyc/harness-sweep/releases/latest/download/harness-sweep-linux-x64.tar.gz | tar -xz
./harness-sweep
```

**Windows (x64 PowerShell)**
```powershell
Invoke-WebRequest -Uri "https://github.com/ysysycyc/harness-sweep/releases/latest/download/harness-sweep-windows-x64.zip" -OutFile "harness-sweep.zip"
Expand-Archive -Path "harness-sweep.zip" -DestinationPath "." -Force
.\harness-sweep.exe
```

> **macOS 提示**：若通过浏览器手动下载压缩包，首次运行可能弹出“无法验证开发者”提示，执行一次 `xattr -d com.apple.quarantine ./harness-sweep` 即可解除隔离（使用上方 `curl` 命令下载不会触发此提示）。

### 方式二 · 从源码构建

环境要求：Node.js 20+、`pnpm`、Rust 1.84+。

```sh
git clone https://github.com/ysysycyc/harness-sweep.git
cd harness-sweep

# 1. 构建内嵌前端静态资源
cd web && pnpm install && pnpm build && cd ..

# 2. 编译单文件可执行程序（自动将 web/dist 嵌入二进制）
cargo build --release
```

编译产物位于 `target/release/harness-sweep`（Windows 为 `harness-sweep.exe`），可复制到 `/usr/local/bin` 等 `PATH` 目录全局使用。

### 常用命令

```sh
# 启动本地网页端并自动打开浏览器（默认扫描 Antigravity）
harness-sweep

# 启动时直接切换到 Claude / Codex / WorkBuddy / DeepSeek 或指定自定义目录 / 固定端口
harness-sweep --harness claude
harness-sweep --harness codex
harness-sweep --harness workbuddy
harness-sweep --harness deepseek
harness-sweep --port 4789 --dir /path/to/data-copy

# 仅启动服务，不自动弹浏览器
harness-sweep ui --port 4789 --no-open

# 纯终端只读扫描（输出磁盘占用 Top 榜单或 JSON）
harness-sweep scan
harness-sweep --harness codex scan --top 20
harness-sweep scan --json
```

---

## 核心特性与安全设计

- **双清理模式一键切换**：
  - **保留会话内容（瘦身模式）**：保留完整对话历史，仅清理勾选的媒体附件、运行日志、会话 Scratch、孤儿/临时垃圾，以及离线对臃肿 SQLite 执行 `VACUUM` 无损压缩。
  - **彻底删除整条会话**：离线自动级联所有 Subagent 子会话，同步删除磁盘文件、摘要索引库（含 FTS5 / `session_index.jsonl`）并回收数据库空间。
- **分级进程门禁（跨 macOS / Windows）**：
  - **随时可扫描**：采用临时快照方式只读 SQLite，绝不与运行中的 Agent 抢 WAL 锁；
  - **在线安全清理**：应用运行时仍可安全清理非活跃会话的静态附件与 `.tmp` 垃圾；
  - **离线硬门禁**：一旦涉及整会话删除、清空共享日志库或 SQLite `VACUUM`，检测到对应进程在运行则前后端双重拦截。
- **三视图工作台 + Islands 双色主题**：
  - **会话树管理**（左树 + 中概况分类 + 右通高附件列表，支持图片/GIF 实时流式预览与一键定位到 Finder / Explorer）、**体检分类**、**大文件榜**；
  - 参考 JetBrains IDEA 的 **One Dark Vivid Islands** 与 **One Light Islands** 双色主题，自动跟随系统浅色/深色模式并支持手动三态切换；
  - 切换 Harness 或重新扫描时提供 **Skeleton Shimmer 骨架屏流光加载**，杜绝旧数据残留闪烁。
- **本地访问安全**：服务仅绑定 `127.0.0.1`，每次启动生成一次性随机 Session Token，前端读取后自动抹除地址栏参数，所有 `/api/*` 强校验请求头防止跨站误调用。

---

## 本地开发与项目结构

```text
harness-sweep/
├── Cargo.toml                  # 根 Rust 工程
├── build.rs                    # 原生 include_bytes! 内嵌 web/dist
├── src/
│   ├── main.rs                 # CLI 入口（ui / scan）
│   ├── server.rs               # 本地 HTTP 服务、Token 鉴权、目录浏览与流式预览
│   ├── process_guard.rs        # 跨平台进程检测（Antigravity / Codex）
│   ├── models.rs               # 跨 Harness 通用领域模型
│   └── adapters/
│       ├── mod.rs              # HarnessAdapter trait + AdapterRegistry
│       ├── antigravity/        # Antigravity 扫描器、pbtxt 解析、SQLite 碎片估算与清理器
│       ├── claude/             # Claude Code JSONL、subagents、file-history 与缓存清理器
│       ├── codex/              # Codex 动态版本 SQLite 扫描器与清理器
│       ├── deepseek/           # DeepSeek Harness (~/.dsh) 投影缓存与工作区索引同步清理器
│       └── workbuddy/          # WorkBuddy SQLite、软删除会话、日志与快照清理器
└── web/                        # React 19 + TypeScript + Tailwind v4 前端
```

```sh
# 运行全部 Rust 单元测试（全隔离临时目录，绝不触碰本机真实数据）
cargo test --lib

# 前端热更新联调（两个终端分别运行）
cargo run -- ui --port 4789 --no-open --no-auth
cd web && pnpm dev
```

## License

[MIT](LICENSE)
