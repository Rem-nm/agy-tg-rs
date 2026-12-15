<div align="center">

# agy-tg-rs

**Antigravity CLI (`agy`)용 경량 단일 프로세스 멀티 Bot Rust Telegram 브리지**

[English](../README.md) | [简体中文](README.zh-CN.md) | [日本語](README.ja.md) | **한국어** | [Deutsch](README.de.md) | [Français](README.fr.md) | [Español](README.es.md) | [Русский](README.ru.md)

[![CI](https://github.com/Rem-nm/agy-tg-rs/actions/workflows/ci.yml/badge.svg)](https://github.com/Rem-nm/agy-tg-rs/actions/workflows/ci.yml)
[![Release](https://img.shields.io/github/v/release/Rem-nm/agy-tg-rs)](https://github.com/Rem-nm/agy-tg-rs/releases)
[![License: MIT](https://img.shields.io/badge/License-MIT-blue.svg)](../LICENSE)

</div>

---

단일 Rust 프로세스에서 여러 Telegram Bot을 **약 6–9 MB RSS**로 동시에 운영합니다(멀티 프로세스 Node.js 대비 메모리 **~95% 절감**). **8개 언어 대화형 설치 마법사(`init` / `add-bot`)**, **2단계 모델→추론 깊이 메뉴**, **미니멀↔일반 모드 전환**, **대화별 Markdown 메모리 핫 리로드**, 네이티브 **`/quota`**, 모바일 친화적 **`/context` & `/compact`** 카드를 제공합니다.

## 주요 기능

- **초경량 & 무의존성 단일 바이너리**: ~9 MB 단일 Rust 바이너리(Rustls + SQLite 내장), Node.js/Python 불필요.
- **단일 프로세스 멀티 Bot 확장**: 하나의 `config.toml`에 여러 `[[bots]]`를 선언하며, `agy-tg-rs add-bot` 명령으로 코드 수정 없이 안전하게 Bot 추가 가능.
- **8개 언어 기본 지원 (`en`, `zh`, `ja`, `ko`, `de`, `fr`, `es`, `ru`)**: 초기 마법사 0단계에서 언어 선택 가능하며, Telegram에서 `/lang`으로 실시간 전환 지원.
- **대화형 설치 마법사 (`agy-tg-rs init` & `add-bot`)**: 로컬 `agy` 자동 탐색, 비표시 토큰 입력 + `getMe` 실시간 검증, 원자적 `chmod 600` `secrets.env` 생성 및 `systemd` 서비스 등록 지원.
- **풍부한 Telegram 경험**: 2단계 모델 선택, `/minimal` 전환, `/memory` 관리, 네이티브 `agy usage --json` 기반 `/quota`, 사진/문서/스티커 입력 및 생성 이미지 자동 회신.
- **보안 및 정책 준수**: 공식 `agy` CLI만 호출하며, 사용자 화이트리스트 필수, 비공개 채팅 전용, 전역 동시성 제한, 프로세스 그룹 정리 및 로그 내 토큰 마스킹 적용.

---

## 빠른 시작

### 사전 요구 사항
1. 공식 Antigravity CLI가 설치·로그인된 Linux 서버 (`agy --help && agy usage`).
2. Telegram Bot Token (`@BotFather`) 및 본인 숫자 User ID (`@userinfobot`).

### 원라인 설치 (권장)

```bash
curl -fsSL https://raw.githubusercontent.com/Rem-nm/agy-tg-rs/main/install.sh | bash
```

### 프리빌드 바이너리 직접 다운로드

[GitHub Releases](https://github.com/Rem-nm/agy-tg-rs/releases/latest)에서 최신 릴리스 바이너리를 직접 다운로드할 수 있습니다:

| 아키텍처 | 다운로드 | SHA-256 체크섬 |
| --- | --- | --- |
| **Linux x86_64** (`amd64`) | [agy-tg-rs-linux-x86_64.tar.gz](https://github.com/Rem-nm/agy-tg-rs/releases/latest/download/agy-tg-rs-linux-x86_64.tar.gz) | [`.sha256`](https://github.com/Rem-nm/agy-tg-rs/releases/latest/download/agy-tg-rs-linux-x86_64.tar.gz.sha256) |
| **Linux ARM64** (`aarch64`) | [agy-tg-rs-linux-aarch64.tar.gz](https://github.com/Rem-nm/agy-tg-rs/releases/latest/download/agy-tg-rs-linux-aarch64.tar.gz) | [`.sha256`](https://github.com/Rem-nm/agy-tg-rs/releases/latest/download/agy-tg-rs-linux-aarch64.tar.gz.sha256) |
| **전체 릴리스 및 체크섬** | [GitHub Releases](https://github.com/Rem-nm/agy-tg-rs/releases) | [SHA256SUMS.txt](https://github.com/Rem-nm/agy-tg-rs/releases/latest/download/SHA256SUMS.txt) |

### 수동 빌드 (Rust 1.89+)

```bash
git clone https://github.com/Rem-nm/agy-tg-rs.git && cd agy-tg-rs
cargo build --release
sudo install -m 0755 target/release/agy-tg-rs /usr/local/bin/agy-tg-rs
agy-tg-rs init --dir /opt/agy-tg-rs
```

---

## 주요 명령어

| 명령어 | 설명 |
| --- | --- |
| `/menu` (`/start`) | 대화형 제어 패널 열기 |
| `/new` · `/stop` | 새 대화 시작 / 현재 작업 및 대기열 즉시 중단 |
| `/model` | 2단계 모델 → 추론 깊이 메뉴 |
| `/minimal [on\|off]` | 미니멀 채팅 / 일반 모드 전환 |
| `/memory [add\|set\|show\|off]` | 대화별 Markdown 전용 메모리 관리 |
| `/lang [en\|zh\|ja\|ko\|de\|fr\|es\|ru]` | 8개 UI 언어 실시간 전환 |
| `/session` · `/resume` · `/continue` | 최근 대화 조회 및 이어서 진행 |
| `/quota` · `/context` · `/compact` | 할당량 조회 / 컨텍스트 카드 및 압축 |
| `/mode` · `/sandbox` · `/workspace` · `/status` | 실행 모드, 샌드박스 및 상태 확인 |

## 추가 Bot 등록

```bash
agy-tg-rs add-bot --dir /opt/agy-tg-rs
```

## License

[MIT](../LICENSE)
