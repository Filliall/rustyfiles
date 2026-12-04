#!/usr/bin/env bash
set -euo pipefail

# OrionFiles Linux installer — builds and installs orionfiles + directlook,
# desktop entry, Freedesktop icons, and optionally sets OrionFiles as the
# default file manager (inode/directory) via xdg-mime.

REPO_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
BIN_DIR="${HOME}/.local/bin"
APP_DIR="${HOME}/.local/share/applications"
ICON_DIR="${HOME}/.local/share/icons/hicolor"
PROFILE="fast"
SET_DEFAULT=0
UNINSTALL=0
SKIP_BUILD=0

usage() {
    cat <<EOF
Uso: ./install-linux.sh [opções]

Opções:
  --profile <fast|release|debug>  Perfil Cargo para compilar (padrão: fast)
  --skip-build                    Instala binários já compilados sem rodar cargo build
  --default                       Define OrionFiles como gerenciador de arquivos padrão (xdg-mime)
  --uninstall                     Remove binários, ícones e .desktop do usuário
  -h, --help                      Mostra esta ajuda
EOF
}

while [[ $# -gt 0 ]]; do
    case "$1" in
        --profile)
            PROFILE="${2:-fast}"
            shift 2
            ;;
        --skip-build)
            SKIP_BUILD=1
            shift
            ;;
        --default)
            SET_DEFAULT=1
            shift
            ;;
        --uninstall)
            UNINSTALL=1
            shift
            ;;
        -h|--help)
            usage
            exit 0
            ;;
        *)
            echo "Opção desconhecida: $1" >&2
            usage >&2
            exit 1
            ;;
    esac
done

if [[ "$UNINSTALL" -eq 1 ]]; then
    echo "Removendo OrionFiles de ${HOME}/.local ..."
    rm -f "${BIN_DIR}/orionfiles" "${BIN_DIR}/directlook"
    rm -f "${APP_DIR}/orionfiles.desktop"
    rm -f "${ICON_DIR}/scalable/apps/orionfiles.svg"
    rm -f "${ICON_DIR}/scalable/apps/directlook.svg"
    rm -f "${ICON_DIR}/256x256/apps/orionfiles.png"
    command -v update-desktop-database >/dev/null 2>&1 && update-desktop-database "${APP_DIR}" || true
    command -v gtk-update-icon-cache >/dev/null 2>&1 && gtk-update-icon-cache -f -t "${ICON_DIR}" >/dev/null 2>&1 || true
    echo "OrionFiles removido."
    exit 0
fi

case "$PROFILE" in
    debug)
        BUILD_FLAGS=()
        OUT_DIR="${REPO_DIR}/target/debug"
        ;;
    release)
        BUILD_FLAGS=(--release)
        OUT_DIR="${REPO_DIR}/target/release"
        ;;
    fast)
        BUILD_FLAGS=(--profile fast)
        OUT_DIR="${REPO_DIR}/target/fast"
        ;;
    *)
        echo "Perfil inválido: ${PROFILE} (use fast, release ou debug)" >&2
        exit 1
        ;;
esac

if [[ "$SKIP_BUILD" -eq 0 ]]; then
    echo "Compilando orionfiles e directlook (perfil: ${PROFILE})..."
    cargo build --manifest-path "${REPO_DIR}/Cargo.toml" "${BUILD_FLAGS[@]}" -p rf-app --bins
fi

for bin in orionfiles directlook; do
    if [[ ! -x "${OUT_DIR}/${bin}" ]]; then
        echo "Erro: binário não encontrado em ${OUT_DIR}/${bin}" >&2
        exit 1
    fi
done

echo "Instalando binários em ${BIN_DIR}..."
install -Dm755 "${OUT_DIR}/orionfiles" "${BIN_DIR}/orionfiles"
install -Dm755 "${OUT_DIR}/directlook" "${BIN_DIR}/directlook"

echo "Instalando ícones em ${ICON_DIR}..."
install -Dm644 "${REPO_DIR}/crates/rf-app/assets/orionfiles.svg" "${ICON_DIR}/scalable/apps/orionfiles.svg"
install -Dm644 "${REPO_DIR}/crates/rf-app/assets/directlook.svg" "${ICON_DIR}/scalable/apps/directlook.svg"
install -Dm644 "${REPO_DIR}/crates/rf-app/assets/orionfiles.png" "${ICON_DIR}/256x256/apps/orionfiles.png"
if command -v rsvg-convert >/dev/null 2>&1; then
    for sz in 48 64 128; do
        mkdir -p "${ICON_DIR}/${sz}x${sz}/apps"
        rsvg-convert -w "${sz}" -h "${sz}" "${REPO_DIR}/crates/rf-app/assets/orionfiles.svg" -o "${ICON_DIR}/${sz}x${sz}/apps/orionfiles.png"
    done
fi

echo "Instalando entrada .desktop em ${APP_DIR}..."
mkdir -p "${APP_DIR}"
sed "s|^Exec=orionfiles|Exec=${BIN_DIR}/orionfiles|g" \
    "${REPO_DIR}/assets/linux/orionfiles.desktop" \
    > "${APP_DIR}/orionfiles.desktop"
chmod 644 "${APP_DIR}/orionfiles.desktop"

# Clear stale KDE icon cache so desktop menus/taskbars pick up the new icon immediately
rm -f "${HOME}/.cache/icon-cache.kcache" 2>/dev/null || true
command -v update-desktop-database >/dev/null 2>&1 && update-desktop-database "${APP_DIR}" || true
command -v gtk-update-icon-cache >/dev/null 2>&1 && gtk-update-icon-cache -f -t "${ICON_DIR}" >/dev/null 2>&1 || true
command -v kbuildsycoca6 >/dev/null 2>&1 && kbuildsycoca6 --noincremental >/dev/null 2>&1 || true

if [[ "$SET_DEFAULT" -eq 1 ]]; then
    echo "Definindo OrionFiles como gerenciador de arquivos padrão (inode/directory)..."
    xdg-mime default orionfiles.desktop inode/directory
fi

echo ""
echo "Instalação concluída!"
echo "  Binários : ${BIN_DIR}/orionfiles, ${BIN_DIR}/directlook"
echo "  Atalho   : ${APP_DIR}/orionfiles.desktop"
if [[ ":${PATH}:" != *":${BIN_DIR}:"* ]]; then
    echo "  Dica     : adicione ${BIN_DIR} ao seu PATH para executar 'orionfiles' de qualquer terminal."
fi
