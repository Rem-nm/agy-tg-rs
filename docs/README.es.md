<div align="center">

# agy-tg-rs

**Puente ligero de Telegram en Rust, monoproceso y multibot para Antigravity CLI (`agy`)**

[English](../README.md) | [简体中文](README.zh-CN.md) | [日本語](README.ja.md) | [한국어](README.ko.md) | [Deutsch](README.de.md) | [Français](README.fr.md) | **Español** | [Русский](README.ru.md)

[![CI](https://github.com/Rem-nm/agy-tg-rs/actions/workflows/ci.yml/badge.svg)](https://github.com/Rem-nm/agy-tg-rs/actions/workflows/ci.yml)
[![Release](https://img.shields.io/github/v/release/Rem-nm/agy-tg-rs)](https://github.com/Rem-nm/agy-tg-rs/releases)
[![License: MIT](https://img.shields.io/badge/License-MIT-blue.svg)](../LICENSE)

</div>

---

Ejecuta uno o varios bots de Telegram en un **único proceso Rust** usando solo **~6–9 MB de RAM** (~95 % menos que puentes Node.js multiproceso). Incluye **asistente interactivo en 8 idiomas (`init` y `add-bot`)**, **menú de 2 niveles Modelo → Esfuerzo**, cambio en vivo **Minimal ↔ Normal**, **memoria Markdown por conversación**, **`/quota`** nativo y tarjetas móviles para **`/context` y `/compact`**.

## Características principales

- **Consumo mínimo y sin dependencias en ejecución**: binario único de ~9 MB (con Rustls y SQLite integrados), sin Node.js ni Python.
- **Multibot en un solo proceso**: define múltiples `[[bots]]` en un `config.toml` y añade más bots en cualquier momento con `agy-tg-rs add-bot`.
- **8 idiomas incluidos (`en`, `zh`, `ja`, `ko`, `de`, `fr`, `es`, `ru`)**: seleccionables en `agy-tg-rs init` y modificables al instante con `/lang`.
- **Asistente guiado (`agy-tg-rs init` y `add-bot`)**: autodetección de `agy`, entrada oculta de tokens + verificación `getMe`, creación atómica `chmod 600` de `secrets.env` y servicio `systemd`.
- **Experiencia completa en Telegram**: menú de modelos en 2 niveles, modo `/minimal`, gestión `/memory`, `/quota` nativo (`agy usage --json`), fotos/documentos/stickers y devolución automática de imágenes generadas.
- **Seguridad y cumplimiento**: invoca únicamente la CLI oficial `agy`, lista blanca obligatoria, solo chats privados, límite global de concurrencia, limpieza de grupos de procesos y ocultación de tokens en logs.

---

## Inicio rápido

### Requisitos
1. Servidor Linux / VPS con Antigravity CLI instalada y con sesión iniciada (`agy --help && agy usage`).
2. Tu Bot Token de Telegram (`@BotFather`) y tu User ID numérico (`@userinfobot`).

### Instalación en una línea (Recomendado)

```bash
curl -fsSL https://raw.githubusercontent.com/Rem-nm/agy-tg-rs/main/install.sh | bash
```

### Descarga directa de binarios precompilados

Descarga los últimos binarios directamente desde [GitHub Releases](https://github.com/Rem-nm/agy-tg-rs/releases/latest):

| Arquitectura | Descarga | Suma SHA-256 |
| --- | --- | --- |
| **Linux x86_64** (`amd64`) | [agy-tg-rs-linux-x86_64.tar.gz](https://github.com/Rem-nm/agy-tg-rs/releases/latest/download/agy-tg-rs-linux-x86_64.tar.gz) | [`.sha256`](https://github.com/Rem-nm/agy-tg-rs/releases/latest/download/agy-tg-rs-linux-x86_64.tar.gz.sha256) |
| **Linux ARM64** (`aarch64`) | [agy-tg-rs-linux-aarch64.tar.gz](https://github.com/Rem-nm/agy-tg-rs/releases/latest/download/agy-tg-rs-linux-aarch64.tar.gz) | [`.sha256`](https://github.com/Rem-nm/agy-tg-rs/releases/latest/download/agy-tg-rs-linux-aarch64.tar.gz.sha256) |
| **Todas las versiones** | [GitHub Releases](https://github.com/Rem-nm/agy-tg-rs/releases) | [SHA256SUMS.txt](https://github.com/Rem-nm/agy-tg-rs/releases/latest/download/SHA256SUMS.txt) |

### Compilación manual (Rust 1.89+)

```bash
git clone https://github.com/Rem-nm/agy-tg-rs.git && cd agy-tg-rs
cargo build --release
sudo install -m 0755 target/release/agy-tg-rs /usr/local/bin/agy-tg-rs
agy-tg-rs init --dir /opt/agy-tg-rs
```

---

## Comandos principales

| Comando | Descripción |
| --- | --- |
| `/menu` (`/start`) | Abrir panel de control interactivo |
| `/new` · `/stop` | Nueva conversación / detener tarea actual y vaciar cola |
| `/model` | Menú de 2 niveles Modelo → Nivel de razonamiento |
| `/minimal [on\|off]` | Alternar entre modo Minimal (chat) y Normal |
| `/memory [add\|set\|show\|off]` | Gestionar memoria Markdown por conversación |
| `/lang [en\|zh\|ja\|ko\|de\|fr\|es\|ru]` | Cambiar idioma en vivo |
| `/session` · `/resume` · `/continue` | Explorar y reanudar conversaciones recientes |
| `/quota` · `/context` · `/compact` | Consultar cuota / contexto y compactar |
| `/mode` · `/sandbox` · `/workspace` · `/status` | Modo de ejecución, sandbox y estado |

## Añadir otro bot

```bash
agy-tg-rs add-bot --dir /opt/agy-tg-rs
```

## License

[MIT](../LICENSE)
