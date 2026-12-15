<div align="center">

# agy-tg-rs

**Leichtgewichtige Single-Process Multi-Bot Rust Telegram-Bridge für Antigravity CLI (`agy`)**

[English](../README.md) | [简体中文](README.zh-CN.md) | [日本語](README.ja.md) | [한국어](README.ko.md) | **Deutsch** | [Français](README.fr.md) | [Español](README.es.md) | [Русский](README.ru.md)

[![CI](https://github.com/Rem-nm/agy-tg-rs/actions/workflows/ci.yml/badge.svg)](https://github.com/Rem-nm/agy-tg-rs/actions/workflows/ci.yml)
[![Release](https://img.shields.io/github/v/release/Rem-nm/agy-tg-rs)](https://github.com/Rem-nm/agy-tg-rs/releases)
[![License: MIT](https://img.shields.io/badge/License-MIT-blue.svg)](../LICENSE)

</div>

---

Betreibt einen oder mehrere Telegram-Bots in einem **einzigen Rust-Prozess** mit **~6–9 MB RSS** (~95 % weniger RAM als Multi-Prozess-Node.js-Bridges). Inklusive **8-sprachigem Einrichtungsassistenten (`init` & `add-bot`)**, **2-stufigem Modell→Denktiefe-Menü**, **Minimal↔Normal-Umschaltung**, **Markdown-Konversationsspeicher**, nativem **`/quota`** sowie mobilfreundlichen **`/context`- & `/compact`**-Karten.

## Hauptfunktionen

- **Minimaler Ressourcenverbrauch**: Einzelne ~9 MB Rust-Binärdatei (mit Rustls + SQLite), keine Node.js-/Python-Laufzeit nötig.
- **Ein Prozess, beliebig viele Bots**: Mehrere `[[bots]]` in einer `config.toml`; neue Bots lassen sich jederzeit per `agy-tg-rs add-bot` sicher ergänzen.
- **8 Sprachen ab Werk (`en`, `zh`, `ja`, `ko`, `de`, `fr`, `es`, `ru`)**: Sprachwahl direkt in `agy-tg-rs init` sowie Live-Wechsel per `/lang` in Telegram.
- **Interaktive Einrichtung (`agy-tg-rs init` & `add-bot`)**: Automatische `agy`-Erkennung, verdeckte Token-Eingabe + `getMe`-Prüfung, atomares `chmod 600` für `secrets.env` und `systemd`-Integration.
- **Komfortable Bedienung**: 2-stufiges Modellmenü, `/minimal`-Modus, `/memory`-Verwaltung, natives `/quota`, Foto-/Dokument-/Sticker-Eingabe und automatische Rückgabe generierter Bilder.
- **Sicherheit & Compliance**: Ruft ausschließlich die offizielle lokale `agy`-CLI auf; Pflicht-Whitelist, privater Chat-Modus, globale Parallelitätsbegrenzung, Prozessgruppen-Bereinigung und Token-Redaktion in Logs.

---

## Schnellstart

### Voraussetzungen
1. Linux-Server / VPS mit installierter & angemeldeter Antigravity CLI (`agy --help && agy usage`).
2. Telegram Bot-Token (`@BotFather`) und eigene numerische User-ID (`@userinfobot`).

### Einzeiler-Installation (Empfohlen)

```bash
curl -fsSL https://raw.githubusercontent.com/Rem-nm/agy-tg-rs/main/install.sh | bash
```

### Vorgefertigte Binärdateien direkt herunterladen

Laden Sie die neuesten Release-Binärdateien direkt von [GitHub Releases](https://github.com/Rem-nm/agy-tg-rs/releases/latest) herunter:

| Architektur | Download | SHA-256-Prüfsumme |
| --- | --- | --- |
| **Linux x86_64** (`amd64`) | [agy-tg-rs-linux-x86_64.tar.gz](https://github.com/Rem-nm/agy-tg-rs/releases/latest/download/agy-tg-rs-linux-x86_64.tar.gz) | [`.sha256`](https://github.com/Rem-nm/agy-tg-rs/releases/latest/download/agy-tg-rs-linux-x86_64.tar.gz.sha256) |
| **Linux ARM64** (`aarch64`) | [agy-tg-rs-linux-aarch64.tar.gz](https://github.com/Rem-nm/agy-tg-rs/releases/latest/download/agy-tg-rs-linux-aarch64.tar.gz) | [`.sha256`](https://github.com/Rem-nm/agy-tg-rs/releases/latest/download/agy-tg-rs-linux-aarch64.tar.gz.sha256) |
| **Alle Releases & Prüfsummen** | [GitHub Releases](https://github.com/Rem-nm/agy-tg-rs/releases) | [SHA256SUMS.txt](https://github.com/Rem-nm/agy-tg-rs/releases/latest/download/SHA256SUMS.txt) |

### Manueller Build (Rust 1.89+)

```bash
git clone https://github.com/Rem-nm/agy-tg-rs.git && cd agy-tg-rs
cargo build --release
sudo install -m 0755 target/release/agy-tg-rs /usr/local/bin/agy-tg-rs
agy-tg-rs init --dir /opt/agy-tg-rs
```

---

## Befehlsübersicht

| Befehl | Beschreibung |
| --- | --- |
| `/menu` (`/start`) | Interaktives Kontrollpanel öffnen |
| `/new` · `/stop` | Neue Sitzung starten / aktuellen Lauf & Warteschlange sofort stoppen |
| `/model` | 2-stufiges Modell- & Denktiefe-Menü |
| `/minimal [on\|off]` | Zwischen Minimal- und Normal-Modus wechseln |
| `/memory [add\|set\|show\|off]` | Konversationsspeicher (Markdown) verwalten |
| `/lang [en\|zh\|ja\|ko\|de\|fr\|es\|ru]` | Sprache live umschalten |
| `/session` · `/resume` · `/continue` | Frühere Konversationen durchsuchen & fortsetzen |
| `/quota` · `/context` · `/compact` | Kontingent abfragen / Kontext anzeigen & komprimieren |
| `/mode` · `/sandbox` · `/workspace` · `/status` | Ausführungsmodus, Sandbox & Status |

## Weiteren Bot hinzufügen

```bash
agy-tg-rs add-bot --dir /opt/agy-tg-rs
```

## License

[MIT](../LICENSE)
