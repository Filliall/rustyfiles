#!/usr/bin/env bash
set -euo pipefail

# RustyFiles Linux installer — builds and installs rustyfiles + directlook,
# desktop entry, Freedesktop icons, and optionally sets RustyFiles as the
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
  --default                       Define RustyFiles como gerenciador de arquivos padrão (xdg-mime)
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
    echo "Removendo RustyFiles de ${HOME}/.local ..."
    rm -f "${BIN_DIR}/rustyfiles" "${BIN_DIR}/directlook"
    rm -f "${APP_DIR}/rustyfiles.desktop"
    rm -f "${ICON_DIR}/scalable/apps/rustyfiles.svg"
    rm -f "${ICON_DIR}/scalable/apps/directlook.svg"
    rm -f "${ICON_DIR}/256x256/apps/rustyfiles.png"
    command -v update-desktop-database >/dev/null 2>&1 && update-desktop-database "${APP_DIR}" || true
    command -v gtk-update-icon-cache >/dev/null 2>&1 && gtk-update-icon-cache -f -t "${ICON_DIR}" >/dev/null 2>&1 || true
    echo "RustyFiles removido."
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
    echo "Compilando rustyfiles e directlook (perfil: ${PROFILE})..."
    cargo build --manifest-path "${REPO_DIR}/Cargo.toml" "${BUILD_FLAGS[@]}" -p rf-app --bins
fi

for bin in rustyfiles directlook; do
    if [[ ! -x "${OUT_DIR}/${bin}" ]]; then
        echo "Erro: binário não encontrado em ${OUT_DIR}/${bin}" >&2
        exit 1
    fi
done

echo "Instalando binários em ${BIN_DIR}..."
install -Dm755 "${OUT_DIR}/rustyfiles" "${BIN_DIR}/rustyfiles"
install -Dm755 "${OUT_DIR}/directlook" "${BIN_DIR}/directlook"

echo "Instalando ícones em ${ICON_DIR}..."
install -Dm644 "${REPO_DIR}/crates/rf-app/assets/rustyfiles.svg" "${ICON_DIR}/scalable/apps/rustyfiles.svg"
install -Dm644 "${REPO_DIR}/crates/rf-app/assets/directlook.svg" "${ICON_DIR}/scalable/apps/directlook.svg"
install -Dm644 "${REPO_DIR}/crates/rf-app/assets/rustyfiles.png" "${ICON_DIR}/256x256/apps/rustyfiles.png"

echo "Instalando entrada .desktop em ${APP_DIR}..."
mkdir -p "${APP_DIR}"
sed "s|^Exec=rustyfiles|Exec=${BIN_DIR}/rustyfiles|g" \
    "${REPO_DIR}/assets/linux/rustyfiles.desktop" \
    > "${APP_DIR}/rustyfiles.desktop"
chmod 644 "${APP_DIR}/rustyfiles.desktop"

command -v update-desktop-database >/dev/null 2>&1 && update-desktop-database "${APP_DIR}" || true
command -v gtk-update-icon-cache >/dev/null 2>&1 && gtk-update-icon-cache -f -t "${ICON_DIR}" >/dev/null 2>&1 || true

if [[ "$SET_DEFAULT" -eq 1 ]]; then
    echo "Definindo RustyFiles como gerenciador de arquivos padrão (inode/directory)..."
    xdg-mime default rustyfiles.desktop inode/directory
fi

echo ""
echo "Instalação concluída!"
echo "  Binários : ${BIN_DIR}/rustyfiles, ${BIN_DIR}/directlook"
echo "  Atalho   : ${APP_DIR}/rustyfiles.desktop"
if [[ ":${PATH}:" != *":${BIN_DIR}:"* ]]; then
    echo "  Dica     : adicione ${BIN_DIR} ao seu PATH para executar 'rustyfiles' de qualquer terminal."
fi
