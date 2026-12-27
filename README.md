# Switch Installer

A desktop app to install games (`.nsp`, `.nsz`, `.xci`, `.xcz`) on a Nintendo
Switch running **DBI**, over a USB cable using DBI's **MTP responder** mode.
Runs on **Arch Linux** and **Windows**.

> Unofficial project, not affiliated with Nintendo. Use it to install backups of
> games you own and homebrew.

> The app's interface is in Spanish.

## Features

- **Connection status:** shows whether the Switch is connected in DBI mode and
  whether your games folder is found.
- **Switch storage:** one bar for the microSD card and one for internal memory.
  When you select games, it shows how much space will be left and changes color:
  green if they fit, amber if storage will be almost full, red if they don't fit
  (with how many GB are missing).
- **Game list:** scans the folder you choose, including subfolders. Has a search
  box and shows each file's size and type. `.nsz` and `.xcz` files are marked
  because they are compressed, so their installed size is an estimate.
- **Install queue:** games are copied one after another, with a bar for the
  current file and one for the whole queue, plus speed, elapsed time, time left,
  per-game status and a cancel button.
- **Guard rails:** the **Instalar** (Install) button is disabled, with the reason
  shown, when the Switch isn't connected, the games don't fit, or an install is
  already running.

## Before you start (on the Switch)

1. Open **DBI**.
2. Connect the USB cable to your computer.
3. In DBI choose **Run MTP responder**.

## Arch Linux

You need `gvfs` and `gvfs-mtp`, because on Linux the app talks to the Switch
through GVfs.

### Install with the PKGBUILD

```sh
git clone https://github.com/Marselo203/switch-install.git
cd switch-install/packaging/arch
makepkg -si
```

This installs `switch-install` and adds **Instalador para Switch** to your app
launcher.

### Build by hand

```sh
sudo pacman -S --needed rust gvfs gvfs-mtp
cargo build --release
./target/release/switch-install
```

### Optional: mount the Switch as soon as it's plugged in

The app mounts the Switch by itself when it needs to. If you also want it to
show up in your file manager as soon as you connect it, add this udev rule:

```sh
# /etc/udev/rules.d/70-switch-dbi.rules
ACTION=="add", SUBSYSTEM=="usb", ENV{DEVTYPE}=="usb_device", ATTR{idVendor}=="057e", ATTR{idProduct}=="201d", TAG+="systemd", ENV{SYSTEMD_USER_WANTS}+="switch-mount.service"
```

You also need a user service `switch-mount.service` that runs `gio mount` with
your Switch's MTP address. You can find that address with `gio mount -li`.

## Windows

Nothing else to install: the app uses Windows' own API for MTP devices
(Windows Portable Devices, WPD).

### Download

Get `switch-install-windows-x86_64.exe` from the repo's **Releases** page and
run it.

### Build

Install Rust from <https://rustup.rs>, then run:

```powershell
cargo build --release
.\target\release\switch-install.exe
```

## Usage

1. Open the app.
2. Click **Cambiar…** (Change) and choose the folder that holds your games. It's
   remembered for next time.
3. Tick the games you want to install.
4. Pick the destination: **microSD** or **Memoria interna** (internal memory).
5. Click **Instalar** (Install).

While installing, don't unplug the cable or leave DBI.

### From the terminal

```sh
switch-install                       # open the window
switch-install --cli                 # menu in the terminal
switch-install sd   game1.xci ...    # install straight to the microSD card
switch-install nand game.nsp         # install straight to internal memory
```

## Troubleshooting

| Problem | What to do |
|---|---|
| "Switch no conectado" (Switch not connected) | Check that DBI is on **Run MTP responder**, and try another USB cable or port. |
| The copy fails right away | Look at the Switch screen. If DBI mentions *keys*, *firmware* or *system version*, the game needs newer firmware. |
| The copy stops halfway | Close other programs using the Switch, such as your file manager, and try again. |
| Storage shows "Sin datos" (no data) | The Switch is busy with another copy. Wait for it to finish and click **Actualizar** (Refresh). |

## How it's built

Written in Rust. The window uses [egui](https://github.com/emilk/egui).

| File | Contents |
|---|---|
| `src/main.rs` | Entry point and terminal mode. |
| `src/gui.rs` | The window. |
| `src/core.rs` | Game list, sizes and settings. |
| `src/mtp_linux.rs` | Talking to the Switch on Linux, through GVfs (`gio`). |
| `src/mtp_windows.rs` | Talking to the Switch on Windows, through WPD. |

Tests: `cargo test`.

Pushing a `v*` tag to GitHub runs `.github/workflows/release.yml`, which builds
the Linux and Windows binaries and uploads them to **Releases**.

## License

MIT. See [LICENSE](LICENSE).
