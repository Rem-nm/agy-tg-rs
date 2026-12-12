#!/usr/bin/env bash
set -euo pipefail

# agy-tg-rs 一键安装与初始化引导脚本
# 支持两种运行方式：
#   1) 本地仓库目录内运行：./install.sh [--dir /opt/agy-tg-rs] [--no-init]
#   2) 远端一键安装：
#      curl -fsSL https://raw.githubusercontent.com/Rem-nm/agy-tg-rs/main/install.sh | bash

INSTALL_DIR="/opt/agy-tg-rs"
BIN_PATH="/usr/local/bin/agy-tg-rs"
RUN_INIT=1
FROM_SOURCE=0
REPO="${AGY_TG_RS_REPO:-Rem-nm/agy-tg-rs}"
TMP_DIR=""
TMP_CLONE=""

cleanup() {
  if [[ -n "${TMP_DIR:-}" && -d "$TMP_DIR" ]]; then
    rm -rf "$TMP_DIR"
  fi
  if [[ -n "${TMP_CLONE:-}" && -d "$TMP_CLONE" ]]; then
    rm -rf "$TMP_CLONE"
  fi
}
trap cleanup EXIT

while [[ $# -gt 0 ]]; do
  case "$1" in
    --dir|-d)
      INSTALL_DIR="${2:?missing value for --dir}"
      shift 2
      ;;
    --bin)
      BIN_PATH="${2:?missing value for --bin}"
      shift 2
      ;;
    --repo)
      REPO="${2:?missing value for --repo}"
      shift 2
      ;;
    --from-source)
      FROM_SOURCE=1
      shift
      ;;
    --no-init)
      RUN_INIT=0
      shift
      ;;
    --help|-h)
      cat <<'EOF'
agy-tg-rs 安装脚本

用法:
  ./install.sh [选项]

选项:
  --dir <path>     配置与数据目录（默认: /opt/agy-tg-rs）
  --bin <path>     二进制安装路径（默认: /usr/local/bin/agy-tg-rs）
  --repo <o/r>     GitHub 仓库（用于拉取预编译 Release，如 user/agy-tg-rs）
  --from-source    强制使用本机 Rust 源码编译
  --no-init        仅安装二进制，不自动进入交互式初始化向导
  -h, --help       显示帮助
EOF
      exit 0
      ;;
    *)
      echo "❌ 未知参数: $1" >&2
      exit 1
      ;;
  esac
done

BIN_DIR="$(dirname "$BIN_PATH")"
SUDO=""
if [[ "$(id -u)" -ne 0 ]]; then
  if [[ -d "$BIN_DIR" && -w "$BIN_DIR" ]]; then
    SUDO=""
  elif [[ ! -d "$BIN_DIR" && -w "$(dirname "$BIN_DIR")" ]]; then
    SUDO=""
  elif command -v sudo >/dev/null 2>&1; then
    SUDO="sudo"
  else
    echo "⚠️ 当前非 root 且目标目录不可写，建议通过 --bin \"\$HOME/.local/bin/agy-tg-rs\" 安装到用户目录。"
  fi
fi

echo "============================================================"
echo "  🚀 agy-tg-rs 安装程序"
echo "============================================================"

# 1. 检测 Antigravity CLI (agy)
AGY_FOUND=""
for cand in "${HOME}/.local/bin/agy" "/root/.local/bin/agy" "$(command -v agy 2>/dev/null || true)"; do
  if [[ -n "$cand" && -x "$cand" ]]; then
    AGY_FOUND="$cand"
    break
  fi
done
if [[ -n "$AGY_FOUND" ]]; then
  echo "✅ 已检测到 Antigravity CLI: $AGY_FOUND"
else
  echo "⚠️ 尚未检测到 agy CLI，请确认已安装并执行过 \`agy login\`（稍后向导中也可手动填写路径）。"
fi

ARCH="$(uname -m)"
OS="$(uname -s | tr '[:upper:]' '[:lower:]')"
echo "ℹ️  系统架构: ${OS}/${ARCH}"

INSTALLED_FROM_RELEASE=0

# 2. 若指定了 GitHub 仓库且未强制源码编译，优先尝试下载预编译 Release
if [[ "$FROM_SOURCE" -eq 0 && -n "$REPO" && "$OS" == "linux" ]]; then
  TARGET_ASSET=""
  case "$ARCH" in
    x86_64|amd64) TARGET_ASSET="agy-tg-rs-linux-x86_64.tar.gz" ;;
    aarch64|arm64) TARGET_ASSET="agy-tg-rs-linux-aarch64.tar.gz" ;;
  esac
  if [[ -n "$TARGET_ASSET" ]] && command -v curl >/dev/null 2>&1 && command -v tar >/dev/null 2>&1; then
    URL="https://github.com/${REPO}/releases/latest/download/${TARGET_ASSET}"
    TMP_DIR="$(mktemp -d)"
    echo "⬇️  尝试下载预编译包: $URL"
    if curl -fsSL "$URL" -o "${TMP_DIR}/${TARGET_ASSET}" && tar -xzf "${TMP_DIR}/${TARGET_ASSET}" -C "${TMP_DIR}"; then
      if [[ -f "${TMP_DIR}/agy-tg-rs" ]]; then
        $SUDO mkdir -p "$BIN_DIR"
        $SUDO install -m 0755 "${TMP_DIR}/agy-tg-rs" "$BIN_PATH"
        INSTALLED_FROM_RELEASE=1
        echo "✅ 已安装预编译二进制到: $BIN_PATH"
      fi
    else
      echo "ℹ️  未找到对应架构的预编译 Release，将回退至本机源码编译。"
    fi
    rm -rf "$TMP_DIR"
    TMP_DIR=""
  fi
fi

# 3. 本地源码编译安装
if [[ "$INSTALLED_FROM_RELEASE" -eq 0 ]]; then
  SCRIPT_PATH="${BASH_SOURCE[0]:-}"
  SCRIPT_DIR=""
  if [[ -n "$SCRIPT_PATH" && -f "$SCRIPT_PATH" ]]; then
    SCRIPT_DIR="$(cd "$(dirname "$SCRIPT_PATH")" && pwd)"
  fi
  SRC_DIR=""

  if [[ -n "$SCRIPT_DIR" && -f "${SCRIPT_DIR}/Cargo.toml" ]]; then
    SRC_DIR="$SCRIPT_DIR"
  elif [[ -n "$REPO" ]]; then
    if ! command -v git >/dev/null 2>&1; then
      echo "❌ 源码编译回退需要 git，请先安装 git。" >&2
      exit 1
    fi
    TMP_CLONE="$(mktemp -d)"
    echo "⬇️  克隆仓库 https://github.com/${REPO}.git ..."
    git clone --depth 1 "https://github.com/${REPO}.git" "$TMP_CLONE"
    SRC_DIR="$TMP_CLONE"
  else
    echo "❌ 当前目录未找到 Cargo.toml，且未通过 --repo 指定 GitHub 仓库。" >&2
    exit 1
  fi

  if ! command -v cargo >/dev/null 2>&1; then
    if ! command -v curl >/dev/null 2>&1; then
      echo "❌ 自动安装 Rust 工具链需要 curl，请先安装 curl。" >&2
      exit 1
    fi
    echo "📦 未检测到 Rust 工具链，正在自动安装 rustup (stable)..."
    curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh -s -- -y --default-toolchain stable
    # shellcheck disable=SC1091
    source "${HOME}/.cargo/env"
  fi

  echo "🔨 正在编译 Release 版本（首次编译约需 1-2 分钟）..."
  (cd "$SRC_DIR" && cargo build --release)
  $SUDO mkdir -p "$BIN_DIR"
  $SUDO install -m 0755 "${SRC_DIR}/target/release/agy-tg-rs" "$BIN_PATH"
  echo "✅ 编译并安装成功: $BIN_PATH ($(ls -lh "$BIN_PATH" | awk '{print $5}'))"
fi

# 4. 自动启动交互式初始化引导向导（即使通过 curl | bash 运行也能正常从 /dev/tty 交互）
if [[ "$RUN_INIT" -eq 1 ]]; then
  echo ""
  echo "🧭 即将进入交互式初始化引导向导（配置 Bot Token、白名单 ID 与 systemd 服务）..."
  echo ""
  if [[ -r /dev/tty ]]; then
    "$BIN_PATH" init --dir "$INSTALL_DIR" </dev/tty
  else
    echo "⚠️ 当前环境无交互终端 (/dev/tty)，请稍后手动执行："
    echo "   $BIN_PATH init --dir $INSTALL_DIR"
  fi
else
  echo ""
  echo "✅ 安装完成！运行以下命令开始交互式引导配置："
  echo "   $BIN_PATH init --dir $INSTALL_DIR"
fi
