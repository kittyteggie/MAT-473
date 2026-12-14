#!/usr/bin/env bash
# Compilar como usuario normal. El instalador recibe el ejecutable ya comprobado.
set -euo pipefail
cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.."
if [[ $EUID == 0 ]]; then
  printf '%s\n' 'Compila sin privilegios de administrador.' >&2
  exit 1
fi
cargo test --locked -p tagbot-agent -p tagbot-bot
cargo build --locked --release -p tagbot-bot --bin tagbot-bot
printf 'Ejecutable para instalar: %s/release/tagbot-bot\n' "${CARGO_TARGET_DIR:-target}"
