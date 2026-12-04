<p align="center">
  <img src="crates/rf-app/assets/orionfiles.svg" width="96" height="96" alt="OrionFiles Icon" />
</p>

<h1 align="center">OrionFiles</h1>

<p align="center">
  <strong>Fast, native Linux file manager built in Rust with GPUI (Wayland / X11 + Vulkan).</strong><br/>
  Focused 100% on Linux desktop integration — built for Orion OS and modern Linux distributions.
</p>

---

## Highlights

- **GPU-accelerated native UI:** Built on Rust + GPUI (`gpui-pre-linux` / Vulkan `wgpu`) with smooth scrolling, tabs, dual-pane mode, Miller columns, grid, and details views.
- **Native Wayland & X11 experience:** In-window overlay menus/flyouts/dropdowns that never lose focus on Wayland, native `app_id`, and automatic dark/light accent detection (KDE `kdeglobals` / GNOME `gsettings`).
- **Built-in pure-Rust media playback:** Play audio and video directly inside the preview pane or **DirectLook** (`Space`) with PipeWire/ALSA audio (`cpal`) and FilmCraft decoders — plus PDF, image, SVG, Markdown, code, and archive previews.
- **Native Wayland Drag-and-Drop:** Drag files and multi-selections inside OrionFiles (folders, sidebar, bookmarks, Shelf) and out to external Linux applications (`wl_data_device` / `text/uri-list`).
- **System Freedesktop Icons:** Automatically discovers and uses your desktop's icon theme (`Breeze`, `Papirus`, `Adwaita`, etc.) from `/usr/share/icons` and `~/.local/share/icons`.
- **Full POSIX & FreeDesktop Integration:**
  - Streaming POSIX directory listing & real-time `inotify` watching
  - FreeDesktop Trash (`~/.local/share/Trash`) with restore & empty
  - Editable **POSIX permissions (`chmod`)** and real owner/group display in Properties
  - Fast copy/move/delete with pause, cancel, bandwidth throttling, and conflict resolution
  - Built-in archive browsing & extraction (`zip`, `7z`, `tar`, `gz`, `zst`, `rar`, `iso`)
  - Default file manager registration via `xdg-mime` (reversible in Settings)
  - LAN file transfer (**Ferry**), parallel search, Git status indicators, and disk usage treemap

---

## Quick Install (Linux)

### Build dependencies

**Debian / Ubuntu:**
```bash
sudo apt install pkg-config libclang-dev libwayland-dev libxkbcommon-dev \
  libxkbcommon-x11-dev libxcb1-dev libvulkan-dev libfontconfig1-dev \
  libfreetype-dev libasound2-dev libpipewire-0.3-dev
```

**Optional runtime tools:** `xdg-open`, `wl-clipboard` (or `xclip`), `kdialog` (or `zenity`), `notify-send`, `poppler-utils` (`pdftoppm`/`pdfinfo`), `git`.

### Build & install to `~/.local`

```bash
# Build optimized binaries (orionfiles + directlook) and install icons + .desktop entry
./install-linux.sh

# Optionally set OrionFiles as your default file manager (inode/directory)
./install-linux.sh --default

# Uninstall
./install-linux.sh --uninstall
```

See [LINUX_PORT.md](LINUX_PORT.md) for architecture details and the Linux roadmap.

---

## License & Credits

Licensed under the **MIT License** — see [LICENSE](LICENSE).

**OrionFiles** is a Linux-focused fork based on [RustyFiles](https://github.com/gelenmedya/rustyfiles) by **Özer Güzel (gelenmedya)** (MIT License).
