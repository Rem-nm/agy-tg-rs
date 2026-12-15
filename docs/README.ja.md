<div align="center">

# agy-tg-rs

**Antigravity CLI (`agy`) 向けの軽量・単一プロセス・マルチ Bot Rust Telegram ブリッジ**

[English](../README.md) | [简体中文](README.zh-CN.md) | **日本語** | [한국어](README.ko.md) | [Deutsch](README.de.md) | [Français](README.fr.md) | [Español](README.es.md) | [Русский](README.ru.md)

[![CI](https://github.com/Rem-nm/agy-tg-rs/actions/workflows/ci.yml/badge.svg)](https://github.com/Rem-nm/agy-tg-rs/actions/workflows/ci.yml)
[![Release](https://img.shields.io/github/v/release/Rem-nm/agy-tg-rs)](https://github.com/Rem-nm/agy-tg-rs/releases)
[![License: MIT](https://img.shields.io/badge/License-MIT-blue.svg)](../LICENSE)

</div>

---

1 つの Rust プロセスで複数の Telegram Bot を同時運用でき、**常駐メモリはわずか ~6–9 MB**（マルチプロセス Node.js 構成比で約 **95% 削減**）。**8 言語対応の対話型セットアップ（`init` / `add-bot`）**、**2 段階モデル→推論深度メニュー**、**ミニマル↔通常 UI 切替**、**会話別 Markdown メモリ自動読込**、ネイティブ **`/quota`**、見やすい **`/context`・`/compact`** カードを備えています。

## 主な特徴

- **超軽量・ランタイム依存なし**：単一バイナリ（~9 MB、Rustls + SQLite 内蔵）。Node.js や Python は不要で、複数 Bot 同時稼働でも常駐メモリは約 **6–9 MB**。
- **単一プロセスで複数 Bot を拡張**：1 つの `config.toml` に複数の `[[bots]]` を定義可能。`agy-tg-rs add-bot` でコード変更なしに安全に追加できます。
- **8 言語標準対応（`en`, `zh`, `ja`, `ko`, `de`, `fr`, `es`, `ru`）**：初期設定時に言語を選択でき、運用中も `/lang` でリアルタイム切替可能。
- **対話型セットアップ（`agy-tg-rs init` / `add-bot`）**：`agy` バイナリ自動検出、非表示 Token 入力 + `getMe` オンライン検証、原子 `chmod 600` の `secrets.env` 生成、`systemd` サービス自動登録に対応。
- **高機能な Telegram UI**：2 段階モデル選択、`/minimal` 切替、`/memory` 管理、ネイティブ `agy usage --json` による `/quota`、モバイル最適化 `/context`・`/compact`、画像/ファイル/スタンプ入力対応。
- **厳格なセキュリティとコンプライアンス**：公式 `agy` CLI のみを呼び出し、ホワイトリスト必須・私信限定・同時実行数制限・プロセスグループ終了・ログ内の Token 自動マスクを標準装備。

---

## クイックスタート

### 前提条件
1. 公式 Antigravity CLI がインストール・ログイン済みの Linux サーバー（`agy --help && agy usage`）。
2. Telegram Bot Token（`@BotFather`）とご自身の数値 User ID（`@userinfobot`）。

### ワンライナーインストール（推奨）

```bash
curl -fsSL https://raw.githubusercontent.com/Rem-nm/agy-tg-rs/main/install.sh | bash
```

### ビルド済みバイナリの直接ダウンロード

最新のリリースバイナリを [GitHub Releases](https://github.com/Rem-nm/agy-tg-rs/releases/latest) から直接ダウンロードできます：

| アーキテクチャ | ダウンロード | SHA-256 チェックサム |
| --- | --- | --- |
| **Linux x86_64** (`amd64`) | [agy-tg-rs-linux-x86_64.tar.gz](https://github.com/Rem-nm/agy-tg-rs/releases/latest/download/agy-tg-rs-linux-x86_64.tar.gz) | [`.sha256`](https://github.com/Rem-nm/agy-tg-rs/releases/latest/download/agy-tg-rs-linux-x86_64.tar.gz.sha256) |
| **Linux ARM64** (`aarch64`) | [agy-tg-rs-linux-aarch64.tar.gz](https://github.com/Rem-nm/agy-tg-rs/releases/latest/download/agy-tg-rs-linux-aarch64.tar.gz) | [`.sha256`](https://github.com/Rem-nm/agy-tg-rs/releases/latest/download/agy-tg-rs-linux-aarch64.tar.gz.sha256) |
| **全リリース一覧** | [GitHub Releases](https://github.com/Rem-nm/agy-tg-rs/releases) | [SHA256SUMS.txt](https://github.com/Rem-nm/agy-tg-rs/releases/latest/download/SHA256SUMS.txt) |

### 手動ビルド（Rust 1.89+）

```bash
git clone https://github.com/Rem-nm/agy-tg-rs.git && cd agy-tg-rs
cargo build --release
sudo install -m 0755 target/release/agy-tg-rs /usr/local/bin/agy-tg-rs
agy-tg-rs init --dir /opt/agy-tg-rs
```

---

## 主なコマンド

| コマンド | 説明 |
| --- | --- |
| `/menu` (`/start`) | 対話型コントロールパネルを開く |
| `/new` · `/stop` | 新規会話開始 / 実行中タスクとキューを即時停止 |
| `/model` | 2 段階モデル → 推論深度メニュー |
| `/minimal [on\|off]` | ミニマルチャット / 通常モード切替 |
| `/memory [add\|set\|show\|off]` | 会話別 Markdown メモリ管理 |
| `/lang [en\|zh\|ja\|ko\|de\|fr\|es\|ru]` | 8 言語のリアルタイム切替 |
| `/session` · `/resume` · `/continue` | 履歴会話の参照と再開 |
| `/quota` · `/context` · `/compact` | 配額照会 / コンテキスト表示・圧縮 |
| `/mode` · `/sandbox` · `/workspace` · `/status` | 実行モード・サンドボックス・状態確認 |

## Bot の追加

```bash
agy-tg-rs add-bot --dir /opt/agy-tg-rs
```

## License

[MIT](../LICENSE)
