<div align="center">

# agy-tg-rs

**Passerelle Telegram Rust légère, mono-processus et multi-bots pour Antigravity CLI (`agy`)**

[English](../README.md) | [简体中文](README.zh-CN.md) | [日本語](README.ja.md) | [한국어](README.ko.md) | [Deutsch](README.de.md) | **Français** | [Español](README.es.md) | [Русский](README.ru.md)

[![CI](https://github.com/Rem-nm/agy-tg-rs/actions/workflows/ci.yml/badge.svg)](https://github.com/Rem-nm/agy-tg-rs/actions/workflows/ci.yml)
[![Release](https://img.shields.io/github/v/release/Rem-nm/agy-tg-rs)](https://github.com/Rem-nm/agy-tg-rs/releases)
[![License: MIT](https://img.shields.io/badge/License-MIT-blue.svg)](../LICENSE)

</div>

---

Exécutez un ou plusieurs bots Telegram dans un **seul processus Rust** pour seulement **~6–9 Mo de RAM** (~95 % d'économie face aux solutions Node.js multi-processus). Comprend un **assistant d'installation en 8 langues (`init` & `add-bot`)**, un **menu Modèle → Effort en 2 niveaux**, le basculement **Minimal ↔ Normal**, la **mémoire Markdown rechargée à chaud**, **`/quota`** natif et des cartes **`/context` & `/compact`** lisibles sur mobile.

## Fonctionnalités clés

- **Empreinte minimale, zéro dépendance runtime** : binaire unique (~9 Mo, Rustls + SQLite intégrés), sans Node.js ni Python.
- **Multi-bots en un seul processus** : déclarez plusieurs blocs `[[bots]]` dans `config.toml` et ajoutez-en à tout moment via `agy-tg-rs add-bot`.
- **8 langues incluses (`en`, `zh`, `ja`, `ko`, `de`, `fr`, `es`, `ru`)** : choix dès `agy-tg-rs init` et changement instantané dans Telegram avec `/lang`.
- **Assistant guidé (`agy-tg-rs init` & `add-bot`)** : détection d'`agy`, saisie masquée du token + vérification `getMe`, génération atomique `chmod 600` de `secrets.env` et service `systemd`.
- **Expérience Telegram complète** : menu modèle en 2 niveaux, mode `/minimal`, gestion `/memory`, `/quota` via `agy usage --json`, photos/documents/stickers et renvoi automatique des images générées.
- **Sécurité & conformité** : appelle uniquement la CLI officielle `agy`, liste blanche obligatoire, chats privés uniquement, limite de concurrence globale, nettoyage de groupe de processus et masquage des tokens dans les journaux.

---

## Démarrage rapide

### Prérequis
1. Serveur Linux / VPS avec Antigravity CLI installée et connectée (`agy --help && agy usage`).
2. Votre Bot Token Telegram (`@BotFather`) et votre User ID numérique (`@userinfobot`).

### Installation en une ligne (Recommandé)

```bash
curl -fsSL https://raw.githubusercontent.com/Rem-nm/agy-tg-rs/main/install.sh | bash
```

### Téléchargement direct des binaires précompilés

Téléchargez directement les derniers binaires depuis [GitHub Releases](https://github.com/Rem-nm/agy-tg-rs/releases/latest) :

| Architecture | Téléchargement | Somme de contrôle SHA-256 |
| --- | --- | --- |
| **Linux x86_64** (`amd64`) | [agy-tg-rs-linux-x86_64.tar.gz](https://github.com/Rem-nm/agy-tg-rs/releases/latest/download/agy-tg-rs-linux-x86_64.tar.gz) | [`.sha256`](https://github.com/Rem-nm/agy-tg-rs/releases/latest/download/agy-tg-rs-linux-x86_64.tar.gz.sha256) |
| **Linux ARM64** (`aarch64`) | [agy-tg-rs-linux-aarch64.tar.gz](https://github.com/Rem-nm/agy-tg-rs/releases/latest/download/agy-tg-rs-linux-aarch64.tar.gz) | [`.sha256`](https://github.com/Rem-nm/agy-tg-rs/releases/latest/download/agy-tg-rs-linux-aarch64.tar.gz.sha256) |
| **Toutes les versions** | [GitHub Releases](https://github.com/Rem-nm/agy-tg-rs/releases) | [SHA256SUMS.txt](https://github.com/Rem-nm/agy-tg-rs/releases/latest/download/SHA256SUMS.txt) |

### Compilation manuelle (Rust 1.89+)

```bash
git clone https://github.com/Rem-nm/agy-tg-rs.git && cd agy-tg-rs
cargo build --release
sudo install -m 0755 target/release/agy-tg-rs /usr/local/bin/agy-tg-rs
agy-tg-rs init --dir /opt/agy-tg-rs
```

---

## Commandes principales

| Commande | Description |
| --- | --- |
| `/menu` (`/start`) | Ouvrir le panneau de contrôle interactif |
| `/new` · `/stop` | Nouvelle conversation / arrêter immédiatement la tâche et la file |
| `/model` | Menu Modèle → Effort de raisonnement en 2 niveaux |
| `/minimal [on\|off]` | Basculer entre mode Minimal (chat) et Normal |
| `/memory [add\|set\|show\|off]` | Gérer la mémoire Markdown par conversation |
| `/lang [en\|zh\|ja\|ko\|de\|fr\|es\|ru]` | Changer la langue en direct |
| `/session` · `/resume` · `/continue` | Parcourir et reprendre des conversations récentes |
| `/quota` · `/context` · `/compact` | Consulter le quota / contexte et compacter |
| `/mode` · `/sandbox` · `/workspace` · `/status` | Mode d'exécution, sandbox et statut |

## Ajouter un autre bot

```bash
agy-tg-rs add-bot --dir /opt/agy-tg-rs
```

## License

[MIT](../LICENSE)
