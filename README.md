# Lumen

A light, Mac-style desktop for Windows 11, written in Rust. A menu bar, a liquid glass dock, a search field, a task manager and more, all in **one exe of about 1.6 MB** with nothing to install.

[**Download Lumen.exe**](https://github.com/harisankar-work/lumen/releases/latest) · [What's new](CHANGELOG.md)

![Lumen's menu bar and dock](docs/desktop.png)

## What is in it

| Part | What it does |
| --- | --- |
| **Menu bar** | The current app, tray icons, memory, sound, Wi-Fi, battery, clock |
| **Dock** | Glass strip with icons that swell under the pointer, pinned apps, Recycle Bin |
| **Search** | Apps, files, sums and unit conversions, web search |
| **Task manager** | What is running and what it uses, quitting apps, startup programs |
| **Control Centre** | Wi-Fi, Bluetooth, sound, brightness, aeroplane mode, night light, battery saver |
| **Battery card** | Level, time left or time to full, battery health, connected Bluetooth devices, last 12 hours |
| **Launchpad** | Every app on pages over the whole screen, with touchpad swipes |
| **Quick Look** | Press Space on a file in Explorer to see pictures, PDFs, Word and Excel files, and videos |
| **Calendar** | A month at a glance under the clock |

## Pictures

| Battery card | Control Centre | Calendar |
| --- | --- | --- |
| ![Battery card](docs/battery.png) | ![Control Centre](docs/control-centre.png) | ![Calendar](docs/calendar.png) |

**Search**

![Search converting 25 km to miles](docs/search.png)

**Task manager**

![Task manager](docs/task-manager.png)

**Launchpad**

![Launchpad](docs/launchpad.png)

**With the glass turned off**

![Lumen without glass](docs/no-glass.png)

**Settings and quitting**

![The dock's menu, with the glass switch and Quit](docs/dock-menu.png)

<img src="docs/menu.png" alt="The sun menu with all settings" width="400">

The pictures show the real app with sample data: the apps, devices, network and numbers are examples.

## Install

1. Download `Lumen.exe` from the [latest release](https://github.com/harisankar-work/lumen/releases/latest).
2. Put it in a folder you want to keep it in and open it.

The exe is not code-signed, so Windows SmartScreen may warn about an unknown publisher. The SHA-256 of the file is in the release notes, so you can check your download:

```powershell
Get-FileHash .\Lumen.exe
```

## Use

- **Search:** `Alt + Space`. If another program already uses that, Lumen takes `Ctrl + Space` or `Ctrl + Alt + Space`.
- **Quick Look:** select a file and press `Space`. `Esc` closes it.
- **Task manager:** in the menu under the sun icon, or open `Lumen.exe` a second time.
- **Battery card:** click the battery. Right-click it for the Windows power settings.
- **Turn the glass off:** sun icon, then **Liquid glass**. Everything becomes solid and plain.
- **Quit:** sun icon, then **Quit Lumen, back to Windows taskbar**. It is also in the menu when you right-click the empty part of the top bar or the dock's own buttons, or type "quit" in Search.

## Remove

Quit Lumen, delete `Lumen.exe`, and delete the folder `%LOCALAPPDATA%\Lumen`, which holds its settings and battery history. If you turned on starting with Windows, turn that off first.

## If something goes wrong

Lumen can hide the Windows taskbar while it runs (sun menu, **Hide the Windows taskbar**). A small helper watches over it and brings the taskbar back when Lumen quits, crashes or is force-closed. If Lumen freezes, the helper closes it and the taskbar is back in about 15 seconds.

If the taskbar ever stays away, open Lumen and quit it, or run:

```powershell
.\Lumen.exe --restore
```

## Good to know

- Made for Windows 11 and tested on one laptop (2880 x 1800 at 200%).
- Uses about 40 to 45 MB of memory when idle.
- The battery card shows only Bluetooth devices that are connected and report their level to Windows. USB dongle devices and mouse DPI are not supported.
- Settings and history stay on your computer. Web search opens your browser with what you typed.

## Build

Needs Rust 1.90 or newer with the MSVC toolchain.

```powershell
cargo test
cargo build --release
```

The exe is then `target\release\lumen.exe`.

## Credits

The glass is drawn with three MIT-licensed crates from [Smooth](https://github.com/fursonek/smooth); see [NOTICE.md](NOTICE.md). The battery card was inspired by the design of [BatteryHub](https://github.com/ferloom/Wireless-Device-Battery-Monitor); none of its code is used.

## Licence

[MIT](LICENSE). The crates in `vendor/` keep their own licences, which are in their folders.
