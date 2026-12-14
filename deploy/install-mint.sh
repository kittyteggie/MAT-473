#!/usr/bin/env bash
# Instalación local en Linux Mint/Ubuntu. Ejecútalo en el servidor de destino.
set -euo pipefail

if [[ "${1:-}" == "--help" ]]; then
  cat <<'HELP'
Uso: sudo bash deploy/install-mint.sh [ruta-del-ejecutable]

Ejecuta este instalador desde la carpeta del proyecto, en tu servidor Linux Mint.
Primero ejecuta bash deploy/build-release.sh como usuario normal.
Instala el binario Rust en /opt/discord-tagbot y su servicio systemd.
El entorno Python separado proporciona yt-dlp y la edición de .env.
Conserva .env y data/ si existen. Solicita el token sin mostrarlo cuando falta.
Necesitas Message Content Intent activado en Discord Developer Portal > Bot.
HELP
  exit 0
fi

if [[ $# -gt 1 ]]; then
  printf '%s\n' 'Solo se admite la ruta del ejecutable. Usa --help para consultar las instrucciones.' >&2
  exit 1
fi

if [[ $EUID -ne 0 ]]; then
  printf '%s\n' 'Ejecuta el instalador con sudo, en el servidor Linux Mint.' >&2
  exit 1
fi

umask 022

TAGBOT_PROJECT_DIR="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.." && pwd)"
TAGBOT_INSTALL_DIR=/opt/discord-tagbot

TAGBOT_BINARY="${1:-$TAGBOT_PROJECT_DIR/target/release/tagbot-bot}"
if [[ ! -f "$TAGBOT_BINARY" || ! -x "$TAGBOT_BINARY" ]]; then
  printf '%s\n' 'Falta el binario. Ejecuta bash deploy/build-release.sh antes de instalar.' >&2
  exit 1
fi

for tagbot_file in deploy/tagbot.service .env.example; do
  if [[ ! -f "$TAGBOT_PROJECT_DIR/$tagbot_file" ]]; then
    printf 'Falta un archivo del proyecto: %s\n' "$tagbot_file" >&2
    exit 1
  fi
done

if ! command -v apt-get >/dev/null || ! command -v systemctl >/dev/null; then
  printf '%s\n' 'Este instalador requiere Linux Mint/Ubuntu y systemd.' >&2
  exit 1
fi

printf '%s\n' 'Instalando Python, ffmpeg e ImageMagick…'
apt-get update
apt-get install -y python3 python3-venv python3-pip ffmpeg imagemagick

TAGBOT_PYTHON=
for tagbot_candidate in python3 python3.14 python3.13 python3.12 python3.11; do
  if command -v "$tagbot_candidate" >/dev/null && \
     "$tagbot_candidate" -c 'import sys; sys.exit(sys.version_info < (3, 11))'; then
    TAGBOT_PYTHON="$(command -v "$tagbot_candidate")"
    break
  fi
done
if [[ -z "$TAGBOT_PYTHON" ]]; then
  printf '%s\n' 'No hay Python 3.11 o posterior disponible. Instálalo antes de continuar.' >&2
  printf '%s\n' 'La versión de Python de algunas ediciones antiguas de Mint es 3.10.' >&2
  exit 1
fi

if ! id discord-tagbot >/dev/null 2>&1; then
  useradd --system --user-group --home-dir "$TAGBOT_INSTALL_DIR" \
    --shell /usr/sbin/nologin discord-tagbot
fi

if [[ -d "$TAGBOT_INSTALL_DIR" && ! -f "$TAGBOT_INSTALL_DIR/pyproject.toml" && ! -f "$TAGBOT_INSTALL_DIR/tagbot-bot" ]]; then
  if [[ -n "$(ls -A -- "$TAGBOT_INSTALL_DIR")" ]]; then
    printf '%s\n' '/opt/discord-tagbot ya contiene archivos de otra instalación. Revisa esa carpeta.' >&2
    exit 1
  fi
fi

# Dejar intacto el entorno original para poder volver a la versión de Python.
install -d -m 755 "$TAGBOT_INSTALL_DIR"
"$TAGBOT_PYTHON" -m venv "$TAGBOT_INSTALL_DIR/.yt-dlp"
"$TAGBOT_INSTALL_DIR/.yt-dlp/bin/python" -m pip install --upgrade 'yt-dlp[default]>=2026.11' python-dotenv
chmod -R u=rwX,go=rX "$TAGBOT_INSTALL_DIR/.yt-dlp"
install -d -m 700 -o discord-tagbot -g discord-tagbot "$TAGBOT_INSTALL_DIR/data"

if [[ ! -f "$TAGBOT_INSTALL_DIR/.env" ]]; then
  install -m 640 -o root -g discord-tagbot \
    "$TAGBOT_PROJECT_DIR/.env.example" "$TAGBOT_INSTALL_DIR/.env"
fi

if ! "$TAGBOT_INSTALL_DIR/.yt-dlp/bin/python" -c \
  'from dotenv import dotenv_values; import sys; sys.exit(not bool(dotenv_values("/opt/discord-tagbot/.env").get("DISCORD_TOKEN", "").strip()))'; then
  if [[ ! -r /dev/tty ]]; then
    printf '%s\n' 'Configura DISCORD_TOKEN en /opt/discord-tagbot/.env y vuelve a ejecutar.' >&2
    exit 1
  fi
  printf '%s\n' 'Introduce aquí el token del bot. No se mostrará ni se enviará al chat.' >/dev/tty
  read -r -s -p 'Token de Discord: ' tagbot_token </dev/tty
  printf '\n' >/dev/tty
  if [[ -z "$tagbot_token" ]]; then
    printf '%s\n' 'El token está vacío. No se ha iniciado el bot.' >&2
    exit 1
  fi
  printf '%s' "$tagbot_token" | "$TAGBOT_INSTALL_DIR/.yt-dlp/bin/python" -c \
    'from dotenv import set_key; import sys; set_key("/opt/discord-tagbot/.env", "DISCORD_TOKEN", sys.stdin.read().strip(), quote_mode="always")'
  unset tagbot_token
fi

chown root:discord-tagbot "$TAGBOT_INSTALL_DIR/.env"
chmod 640 "$TAGBOT_INSTALL_DIR/.env"
install -m 755 -o root -g root "$TAGBOT_BINARY" "$TAGBOT_INSTALL_DIR/tagbot-bot.new"
if systemctl is-active --quiet tagbot.service; then
  systemctl stop tagbot.service
fi
mv -f -- "$TAGBOT_INSTALL_DIR/tagbot-bot.new" "$TAGBOT_INSTALL_DIR/tagbot-bot"
install -m 644 "$TAGBOT_PROJECT_DIR/deploy/tagbot.service" /etc/systemd/system/tagbot.service
systemctl daemon-reload
systemd-analyze verify /etc/systemd/system/tagbot.service
TAGBOT_STARTED_AT="$(date --iso-8601=seconds)"
systemctl enable --now tagbot.service

printf '%s\n' 'Esperando la conexión del bot a Discord…'
for tagbot_attempt in {1..30}; do
  if systemctl is-active --quiet tagbot.service && \
     journalctl -u tagbot.service --since "$TAGBOT_STARTED_AT" --no-pager -o cat | \
     grep -F 'Bot conectado como' >/dev/null; then
    printf '%s\n' 'Bot conectado. El servicio arrancará automáticamente con el servidor.'
    printf '%s\n' 'Prueba /tag show y /tag import en Discord.'
    exit 0
  fi
  sleep 1
done

printf '%s\n' 'El servicio está instalado, pero no se confirmó la conexión en 30 segundos.' >&2
printf '%s\n' 'Revisa el token, Message Content Intent y la conexión del servidor a Discord.' >&2
journalctl -u tagbot.service --since "$TAGBOT_STARTED_AT" -n 30 --no-pager
exit 1
