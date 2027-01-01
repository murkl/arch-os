<div align="center">

<img src="assets/banner.png" alt="Arch OS">

<p>Install <b>Arch Linux</b> with <b>GNOME</b> or the <b>console</b>, plus <b>Recovery</b> and <b>System&nbsp;Manager</b>.</p>

<p><a href="https://github.com/murkl/arch-os/releases/latest"><img src="assets/download.svg" alt="Download the latest ISO, for x86_64 with UEFI"></a></p>

<p>
  <sub><b>Requirements</b></sub>
  <br>
  <picture><source media="(prefers-color-scheme: dark)" srcset="assets/requirements-core-dark.svg"><img src="assets/requirements-core-light.svg" alt="Core: Console, 2 GiB memory, 16 GiB disk"></picture>
  <picture><source media="(prefers-color-scheme: dark)" srcset="assets/requirements-desktop-dark.svg"><img src="assets/requirements-desktop-light.svg" alt="Desktop: GNOME on Wayland, 4 GiB memory, 32 GiB disk"></picture>
</p>

**[➜ Reference](REFERENCE.md)** · **[➜ Contributing](CONTRIBUTING.md)** · **[➜ Telegram](https://t.me/archos_community)**

<p>
  <a href="https://github.com/murkl/arch-os/releases/latest"><img src="https://img.shields.io/github/v/release/murkl/arch-os?style=flat-square&label=release&color=5e81ac" alt="Latest release"></a>
  <a href="https://hosted.weblate.org/engage/arch-os/"><img src="https://img.shields.io/weblate/progress/arch-os?style=flat-square&label=weblate&color=5e81ac" alt="Translated on Weblate"></a>
  <a href="../LICENSE"><img src="https://img.shields.io/github/license/murkl/arch-os?style=flat-square&color=5e81ac" alt="License"></a>
</p>

</div>

## Features

- Minimal base: linux-zen, btrfs, systemd-boot
- GNOME on Wayland or console
- Disk encryption, Secure Boot with own keys
- One password for disk, login and keyring
- Btrfs snapshot before every package change and after every good boot
- Recovery partition with rollback and self-update
- Recovery in boot menu, firmware menu and app grid
- Automatic fallback: fallback image, then Recovery
- Drivers and VM guest tools detected
- Flatpak with GNOME Software or Bazaar
- Browser, terminal, backup app and text editor of choice
- AUR helper, 32-bit support, containers, firewall
- File sharing with Windows and macOS
- [Boot splash](https://github.com/murkl/plymouth-theme-arch-os), [System Manager](https://github.com/murkl/arch-os-manager), [Shell enhancement](https://github.com/murkl/starship-theme-arch-os)
- Zram, OOM protection with GNOME, [tuned defaults](REFERENCE.md#tuning)
- Ranked mirrors, cleaned package cache, disk health monitoring
- Works offline until the next update
- Answers kept after an interruption
- Keyboard and time zone follow the language
- Several languages, translated on [Weblate](https://hosted.weblate.org/engage/arch-os/)

## Installation

1. Write the **[latest ISO](https://github.com/murkl/arch-os/releases/latest)** to a USB stick, for example with **[Ventoy](https://www.ventoy.net)** or **[balenaEtcher](https://etcher.balena.io)**
2. Set the firmware to UEFI, Secure Boot off
3. Boot the USB stick, choose **Core** or **Desktop**, answer the questions, then **Install now**. Needs internet by cable or Wi-Fi
4. After the first reboot, **[turn Secure Boot on](REFERENCE.md#turning-it-on)**

<p align="center"><img src="assets/installer.png" width="100%" alt="Dashboard"><br><sub><b>Dashboard</b> · the main answers at a glance</sub></p>

<p align="center"><img src="assets/installing.png" width="100%" alt="Installation in progress"><br><sub><b>Installation</b> · step by step</sub></p>
