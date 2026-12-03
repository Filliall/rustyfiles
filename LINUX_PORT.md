# OrionFiles — Gerenciador de Arquivos Nativo para Linux (Wayland / X11 + Vulkan)

**OrionFiles** é um fork focado **100% em execução nativa no Linux**, baseado no [RustyFiles](https://github.com/gelenmedya/rustyfiles) (Licença MIT, Copyright © 2026 Özer Güzel), utilizando `gpui-kit` / `gpui-pre-linux` (Wayland + Vulkan via `wgpu`) e uma camada de sistema operacional POSIX/Linux, sem dependência de Wine, Proton ou Win32.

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
- **Reprodução nativa de áudio e vídeo no Linux (`rf-player` + `preview.rs` + `directlook`)**:
  - Saída de áudio real via `cpal 0.18` (ALSA/PipeWire/PulseAudio) em `crates/rf-player/src/audio_out_linux.rs`, validada a 48 kHz estéreo em tempo real.
  - Player em Rust puro (FilmCraft + `cpal`) integrado ao painel de pré-visualização (lateral, inferior e Quick Look) com renderização de quadros de vídeo direto na interface GPUI, barra de progresso/seek, retomada de posição e leitura nativa de metadados (duração, dimensões e FPS).
- **DirectLook nativo no Linux (`directlook`)**:
  - Removido o sufixo `.exe` nas chamadas IPC entre `rustyfiles` e `directlook` (`look/ipc.rs`, `look/app.rs`), fundo opaco garantido no Wayland (`look/mod.rs`) e compilação nativa de ambos os binários (`cargo build -p rf-app --bins`).
- **Arrastar e soltar (Drag-and-Drop) nativo no Linux/Wayland**:
  - Arrastar arquivos (único ou seleção múltipla) em qualquer modo de visualização (Detalhes, Grade e Colunas) funciona tanto **dentro do RustyFiles** (pastas, barra lateral, barra de favoritos, Shelf) quanto **para fora da janela** para outros aplicativos Linux (Chrome, Firefox, Dolphin, Discord, VS Code, etc.) via `gpui` `ExternalDragPayload::Files` → `wl_data_device::start_drag` (`text/uri-list`), com validação POSIX contra drops inválidos (`is_invalid_drop` / `is_invalid_drop_as`).
- **Ícones Freedesktop do sistema por padrão no Linux**:
  - `icon_theme.rs` agora descobre automaticamente pacotes instalados em `~/.local/share/icons`, `~/.icons`, `/usr/local/share/icons` e `/usr/share/icons` (Breeze, Breeze-Dark, Papirus, Adwaita, etc.), filtrando pacotes apenas de cursor e detectando automaticamente o tema ativo do desktop (`kdeglobals` / `gtk-3.0/settings.ini`) como padrão no Linux.
- **Integração de Desktop Linux & Gerenciador Padrão (`xdg-mime`)**:
  - Criados [assets/linux/rustyfiles.desktop](assets/linux/rustyfiles.desktop) e [install-linux.sh](install-linux.sh) (instala `rustyfiles`, `directlook`, ícones SVG/PNG em `~/.local/share/icons/hicolor`, `.desktop` em `~/.local/share/applications` e suporta `--default` / `--uninstall`).
  - A opção **Definir como gerenciador de arquivos padrão** em Configurações → Avançado agora usa `xdg-mime` nativamente no Linux (salvando e restaurando o gerenciador anterior ao desativar).
- **Configurações limpas para Linux**:
  - Ocultadas abas exclusivas de Windows (`Dock`, `Masaüstü`/Desktop Cover e `Hız testi`/Explorer benchmark) e cartões exclusivos de DWM/COM (`HyperGlass`/Mica, tema Explorer, `rustyfiles_dialog.dll`, `catch_explorer_windows`).
- **Permissões POSIX editáveis (`chmod`) nas Propriedades**:
  - Aba Segurança/Permissões em [properties_view.rs](crates/rf-app/src/properties_view.rs) exibe proprietário e grupo reais (`getpwuid`/`getgrgid`), máscara octal/simbólica (`rwxr-xr-x (0755)`), matriz interativa `Owner / Group / Others × r/w/x` e atalho rápido `Allow executing file as program (chmod +x)`.
- **CI Linux no GitHub Actions**:
  - Workflow [.github/workflows/linux.yml](.github/workflows/linux.yml) compila `rustyfiles` e `directlook` no Ubuntu (`x86_64-unknown-linux-gnu`) com perfil `--profile fast` e gera artefato `.tar.gz` pronto para instalação.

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

1. **Polimento adicional e código legado:**
   - Remover arquivos-fonte antigos exclusivos de Windows que não são mais compilados e limpar warnings de `dead_code`.
   - Colunas extras de metadados (EXIF/áudio/vídeo em Rust) e mudança de dono/grupo (`chown`) na UI.
2. **Empacotamento distribuível:**
   - Gerar pacotes AppImage / `.deb` / Flatpak a partir do workflow Linux existente.

---

## Como compilar e executar no Linux

### Dependências de desenvolvimento (sistema)
- Rust toolchain recente (Edition 2024, testado com `rustc 1.100.1`)
- Bibliotecas dev: `wayland-client`, `xkbcommon`, `xcb`, `vulkan`, `fontconfig`, `freetype2`, `alsa`, `libpipewire-0.3`
- Ferramentas opcionais em runtime: `xdg-open`, `wl-clipboard` (ou `xclip`), `kdialog` (ou `zenity`), `notify-send`, `poppler-utils` (`pdftoppm`/`pdfinfo`), `git`

### Build & Execução
```bash
# Build rápido de desenvolvimento (orionfiles + directlook)
cargo build -p rf-app --bins
./target/debug/orionfiles

# Build otimizado (recomendado para uso diário)
cargo build --profile fast -p rf-app --bins
./target/fast/orionfiles

# Instalar no sistema do usuário (~/.local/bin, ícones e .desktop)
./install-linux.sh

# Instalar e definir como gerenciador de arquivos padrão (xdg-mime)
./install-linux.sh --default
```
