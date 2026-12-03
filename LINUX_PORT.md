# RustyFiles — Port Nativo para Linux (Wayland / X11 + Vulkan)

Este branch (`linux`) foca na execução **100% nativa de RustyFiles no Linux**, utilizando `gpui-kit` / `gpui-pre-linux` (Wayland + Vulkan via `wgpu`) e uma camada de sistema operacional POSIX/Linux, sem dependência de Wine, Proton ou Win32.

---

## O que foi feito e já funciona nativamente

### Workspace & GPUI Linux
- Removidas dependências exclusivas de Windows (`windows`, `windows-core`, `windows-collections`, `velopack`, `gpui-pre-windows`, `rf-shellguard`, `tools/gpustress`) e adicionada `libc`.
- Compilação nativa de `gpui-kit 0.9.0` + `gpui-pre-linux 0.3.11` (Wayland/X11 + Vulkan/wgpu).
- **Menus, Flyouts, Dropdowns e Central de Status como overlays dentro da janela** (`fluent_menu`, `flyout`, `select_box`, `status_center`): ancorados na posição exata do cursor/botão, sem janelas `PopUp` soltas que perdem foco no Wayland.
- **Caminhos POSIX (`/`)**: corrigida normalização em `rf_core::history::clean_path`, `look::mod`, argumentos CLI e rótulos de volumes.
- **Fundo sólido/opaco por padrão** quando materiais DWM/Mica não estão disponíveis, mantendo legibilidade no Wayland.
- **Pasta Home do usuário logado (`/home/<usuário>`)** adicionada como item padrão no topo da barra lateral esquerda, junto com as pastas XDG (`Área de Trabalho`, `Downloads`, `Documentos`, `Imagens`, `Músicas`, `Vídeos`).
- **Correção TLS em `addons.rs`**: configurado `ureq` com `webpki-roots` padrão (sem exigir `platform-verifier`).

### Integrações nativas de sistema (`crates/rf-win`)
- **Arquivos e Diretórios:** listagem POSIX em streaming (`listing.rs`), metadados/permissões/MIME (`fileinfo.rs`), diretórios XDG via `dirs` (`known.rs`), monitoramento em tempo real via `inotify` (`watch.rs`).
- **Volumes e Discos:** leitura de `/proc/mounts`, espaço livre/total via `libc::statvfs`, detecção de discos removíveis/USB/SSD/HDD via `/sys/block/*` (`drives.rs`, `volume.rs`).
- **Operações de Arquivo:** cópia/movimentação rápida com progresso, pausa, cancelamento, limite de banda e resolução de conflitos (`fastcopy.rs`), exclusão rápida (`fastdelete.rs`) e **Lixeira FreeDesktop** em `~/.local/share/Trash/{files,info}` com restauração e esvaziamento (`recycle.rs`, `fastrecycle.rs`).
- **Desktop Linux:** abertura de arquivos com `xdg-open`, detecção automática de terminal (`konsole`, `gnome-terminal`, `xfce4-terminal`, `kitty`, `alacritty`, `foot`, `xterm`) (`shell.rs`), clipboard via `wl-copy`/`wl-paste`/`xclip` (`clipboard.rs`), diálogos nativos via `kdialog`/`zenity` (`dialogs.rs`), notificações via `notify-send` (`toast_post.rs`), tema escuro/cor de destaque via KDE `kdeglobals` / GNOME `gsettings` (`accent.rs`), scanner de aplicativos `.desktop` (`apps.rs`), papel de parede e instalação de fontes em `~/.local/share/fonts` (`fileactions.rs`).
- **Instância única / IPC:** sockets Unix em `$XDG_RUNTIME_DIR` (`single_instance.rs`, `handover.rs`), lock de configuração via `libc::flock` (`settings_merge.rs`), detecção de idioma via `LANG`/`LC_ALL` (`i18n.rs`).
- **Recursos preservados em Rust puro:** miniaturas/imagens/SVG/RAW/PSD/design (`thumbs.rs`, `look/decode.rs`), preview de PDF via `pdftoppm`/`pdfinfo` (`look/pdf.rs`), busca paralela com `rayon` (`search.rs`), Git (`git.rs`), uso de disco (`diskusage.rs`), tamanho de pastas (`foldersize.rs`), organizador (`organize.rs`), arquivos compactados (`rf-archive`), transferência em rede local Ferry (`rf-nearby`).

### Recursos Windows isolados em stubs (`win_stubs.rs`, `win_ui_stubs.rs`)
- Dock, substituição do Shell/Explorer, Desktop cover, WinRT HyperGlass, Snipping Tool, Velopack updater, DLL COM de diálogo Open/Save (`rustyfiles_dialog`), Windows Search / Everything, propriedades COM específicas de NTFS.

---

## O que ainda precisa fazer (Roadmap Linux)

1. **DirectLook no Linux (`directlook` binário nativo):**
   - Compilar e testar o binário `directlook` sem o sufixo `.exe` nas chamadas IPC (`crates/rf-app/src/look/ipc.rs`).
2. **Reprodução nativa de áudio e vídeo no Preview / DirectLook:**
   - Substituir o stub `NullSink` em `crates/rf-player/src/audio_out.rs` por saída real via PipeWire / ALSA (`cpal` ou `rodio`) e renderização de frames de vídeo em `gpui` (ou decodificação via FFmpeg/GStreamer).
3. **Drag-and-drop externo (Wayland / X11):**
   - Implementar arrastar arquivos de dentro do RustyFiles para outros aplicativos Linux (`wl_data_device` / `text/uri-list`).
4. **Integração de desktop completa:**
   - Criar arquivo `.desktop`, ícone instalado em `~/.local/share/icons`, script de instalação (`install-linux.sh`) e opção para registrar como gerenciador de arquivos padrão via `xdg-mime default rustyfiles.desktop inode/directory`.
   - Ativar ícones Freedesktop (Breeze/Papirus/Adwaita do sistema em `/usr/share/icons`) por padrão no Linux.
5. **Limpeza de código legado e polimento de UI:**
   - Ocultar nas Configurações as abas/opções exclusivas de Windows (Dock, Desktop cover, HyperGlass, Explorer theme, Velopack/ShellGuard).
   - Remover arquivos-fonte antigos exclusivos de Windows que não são mais compilados e limpar warnings de `dead_code`.
   - Testar e validar atalhos de teclado, colunas de metadados (EXIF/áudio/vídeo em Rust) e propriedades POSIX (dono/grupo/permissões `chmod` editáveis na UI).
6. **Build otimizado e empacotamento:**
   - Validar build `--release` / `--profile fast`, criar workflow GitHub Actions para Linux (`x86_64-unknown-linux-gnu`) e gerar pacotes (AppImage / tarball / `.deb`).

---

## Como compilar e executar no Linux

### Dependências de desenvolvimento (sistema)
- Rust toolchain recente (Edition 2024, testado com `rustc 1.100.1`)
- Bibliotecas dev: `wayland-client`, `xkbcommon`, `xcb`, `vulkan`, `fontconfig`, `freetype2`, `alsa`, `libpipewire-0.3`
- Ferramentas opcionais em runtime: `xdg-open`, `wl-clipboard` (ou `xclip`), `kdialog` (ou `zenity`), `notify-send`, `poppler-utils` (`pdftoppm`/`pdfinfo`), `git`

### Build & Execução
```bash
# Build rápido de desenvolvimento
cargo build -p rf-app --bin rustyfiles
./target/debug/rustyfiles

# Build otimizado (recomendado para uso diário)
cargo build --profile fast -p rf-app --bin rustyfiles
./target/fast/rustyfiles
```
