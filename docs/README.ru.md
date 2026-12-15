<div align="center">

# agy-tg-rs

**Лёгкий однопроцессный мультибот Telegram-мост на Rust для Antigravity CLI (`agy`)**

[English](../README.md) | [简体中文](README.zh-CN.md) | [日本語](README.ja.md) | [한국어](README.ko.md) | [Deutsch](README.de.md) | [Français](README.fr.md) | [Español](README.es.md) | **Русский**

[![CI](https://github.com/Rem-nm/agy-tg-rs/actions/workflows/ci.yml/badge.svg)](https://github.com/Rem-nm/agy-tg-rs/actions/workflows/ci.yml)
[![Release](https://img.shields.io/github/v/release/Rem-nm/agy-tg-rs)](https://github.com/Rem-nm/agy-tg-rs/releases)
[![License: MIT](https://img.shields.io/badge/License-MIT-blue.svg)](../LICENSE)

</div>

---

Запускайте одного или нескольких Telegram-ботов в **едином Rust-процессе** с потреблением **~6–9 МБ ОЗУ** (на ~95 % меньше, чем у многопроцессных Node.js-мостов). Включает **интерактивный мастер настройки на 8 языках (`init` и `add-bot`)**, **двухуровневое меню Модель → Глубина рассуждений**, переключение **Минимальный ↔ Обычный режим**, **Markdown-память диалогов**, нативную **`/quota`** и удобные карточки **`/context` и `/compact`**.

## Ключевые возможности

- **Минимальное потребление и ноль зависимостей**: один бинарник (~9 МБ со встроенными Rustls и SQLite), Node.js и Python не требуются.
- **Несколько ботов в одном процессе**: опишите несколько блоков `[[bots]]` в `config.toml` и добавляйте новых ботов в любой момент через `agy-tg-rs add-bot`.
- **8 языков из коробки (`en`, `zh`, `ja`, `ko`, `de`, `fr`, `es`, `ru`)**: выбор на шаге 0 в `agy-tg-rs init` и мгновенное переключение в Telegram командой `/lang`.
- **Интерактивная настройка (`agy-tg-rs init` и `add-bot`)**: автопоиск `agy`, скрытый ввод токена + онлайн-проверка `getMe`, атомарное создание `secrets.env` (`chmod 600`) и юнита `systemd`.
- **Удобный Telegram-интерфейс**: двухуровневый выбор модели, режим `/minimal`, управление `/memory`, нативная `/quota` (`agy usage --json`), поддержка фото/документов/стикеров и автоотправка сгенерированных изображений.
- **Безопасность и соответствие правилам**: вызывает только официальный локальный `agy` CLI; обязательный белый список, только личные чаты, общий лимит параллелизма, очистка групп процессов и маскировка токенов в логах.

---

## Быстрый старт

### Требования
1. Linux-сервер / VPS с установленным и авторизованным Antigravity CLI (`agy --help && agy usage`).
2. Telegram Bot Token (`@BotFather`) и ваш числовой User ID (`@userinfobot`).

### Установка одной командой (Рекомендуется)

```bash
curl -fsSL https://raw.githubusercontent.com/Rem-nm/agy-tg-rs/main/install.sh | bash
```

### Прямая загрузка готовых бинарных файлов

Скачайте последнюю версию напрямую с [GitHub Releases](https://github.com/Rem-nm/agy-tg-rs/releases/latest):

| Архитектура | Скачать | Контрольная сумма SHA-256 |
| --- | --- | --- |
| **Linux x86_64** (`amd64`) | [agy-tg-rs-linux-x86_64.tar.gz](https://github.com/Rem-nm/agy-tg-rs/releases/latest/download/agy-tg-rs-linux-x86_64.tar.gz) | [`.sha256`](https://github.com/Rem-nm/agy-tg-rs/releases/latest/download/agy-tg-rs-linux-x86_64.tar.gz.sha256) |
| **Linux ARM64** (`aarch64`) | [agy-tg-rs-linux-aarch64.tar.gz](https://github.com/Rem-nm/agy-tg-rs/releases/latest/download/agy-tg-rs-linux-aarch64.tar.gz) | [`.sha256`](https://github.com/Rem-nm/agy-tg-rs/releases/latest/download/agy-tg-rs-linux-aarch64.tar.gz.sha256) |
| **Все релизы и суммы** | [GitHub Releases](https://github.com/Rem-nm/agy-tg-rs/releases) | [SHA256SUMS.txt](https://github.com/Rem-nm/agy-tg-rs/releases/latest/download/SHA256SUMS.txt) |

### Ручная сборка (Rust 1.89+)

```bash
git clone https://github.com/Rem-nm/agy-tg-rs.git && cd agy-tg-rs
cargo build --release
sudo install -m 0755 target/release/agy-tg-rs /usr/local/bin/agy-tg-rs
agy-tg-rs init --dir /opt/agy-tg-rs
```

---

## Основные команды

| Команда | Описание |
| --- | --- |
| `/menu` (`/start`) | Открыть интерактивную панель управления |
| `/new` · `/stop` | Новый диалог / немедленно остановить задачу и очистить очередь |
| `/model` | Двухуровневое меню Модель → Уровень рассуждений |
| `/minimal [on\|off]` | Переключение Минимальный / Обычный режим |
| `/memory [add\|set\|show\|off]` | Управление Markdown-памятью диалога |
| `/lang [en\|zh\|ja\|ko\|de\|fr\|es\|ru]` | Смена языка интерфейса на лету |
| `/session` · `/resume` · `/continue` | Просмотр и возобновление прошлых диалогов |
| `/quota` · `/context` · `/compact` | Проверка квоты / карточка контекста и сжатие |
| `/mode` · `/sandbox` · `/workspace` · `/status` | Режим работы, песочница и статус |

## Добавление нового бота

```bash
agy-tg-rs add-bot --dir /opt/agy-tg-rs
```

## License

[MIT](../LICENSE)
