# Lumen

A light desktop for Windows 11, written in Rust. A menu bar, a glass dock, a search field, a task manager and more, all in **one exe of about 2 MB** with nothing to install.

[**Download Lumen.exe**](https://github.com/harisankar-work/lumen/releases/latest) · [What's new](CHANGELOG.md)

[![Lumen in 45 seconds: the dock, Search, All apps, Control Centre, music, calendar, task manager and battery card](docs/demo.webp)](docs/demo.webp)

Shown with sample data. Download the videos in Full HD, no sound: [this one, 45 seconds](https://github.com/harisankar-work/lumen/raw/main/docs/demo.mp4) (5.2 MB) or [the full tour, 1 min 36 s](https://github.com/harisankar-work/lumen/raw/main/docs/demo-full.mp4) (9.1 MB)

## What is in it

| Part | What it does |
| --- | --- |
| **Menu bar** | The current app, the song that plays, tray icons, memory, keyboard language, sound, Wi-Fi, battery, clock. A dot shows when an app uses the microphone (orange) or the camera (green) |
| **Dock** | Glass strip with icons that swell under the pointer, pinned apps, Recycle Bin |
| **Music player** | The song from Apple Music, YouTube in Chrome or Edge, and other players that report to Windows, with its cover, buttons and a progress bar you can drag |
| **Second screen** | A bar on every screen, and a dock that comes to the screen you are on |
| **Search** | Apps, files, sums and unit conversions, web search |
| **Task manager** | What is running and what it uses, quitting apps, startup programs |
| **Control Centre** | Wi-Fi, Bluetooth, sound, brightness, Do Not Disturb, keep awake, aeroplane mode, night light, battery saver |
| **Battery card** | Level, time left or time to full, battery health, connected Bluetooth devices, last 12 hours |
| **All apps** | Every app on pages over the whole screen, with touchpad swipes |
| **Quick Look** | Press Space on a file in Explorer to see pictures, PDFs, Word and Excel files, and videos |
| **Calendar** | A month at a glance under the clock |

## Pictures

| Battery card | Control Centre | Calendar |
| --- | --- | --- |
| ![Battery card](docs/battery.png) | ![Control Centre](docs/control-centre.png) | ![Calendar](docs/calendar.png) |

**Music player**

<img src="docs/player.png" alt="The music player card" width="460">

**Search**

![Search converting 25 km to miles](docs/search.png)

**Task manager**

![Task manager](docs/task-manager.png)

**All apps**

![All apps](docs/all-apps.png)

**With the glass turned off**

![Lumen without glass](docs/no-glass.png)

**Settings and quitting**

![The dock's menu, with the glass switch and Quit](docs/dock-menu.png)

<img src="docs/menu.png" alt="The sun menu with all settings" width="400">

The pictures show the real app with sample data: the apps, devices, network and numbers are examples.

## Install

Pick one way.

**With winget.** Open Terminal and run:

```powershell
winget install harisankar-work.Lumen
```

Then open a new Terminal window and type `lumen`. If winget cannot find it, run `winget source update` and try again.

**By hand.**

1. Download `Lumen.exe` from the [latest release](https://github.com/harisankar-work/lumen/releases/latest).
2. Put it in a folder you want to keep it in and open it.

### Why does Windows warn me?

Windows may say **"Windows protected your PC"** or that the publisher is unknown. That does not mean it found something bad. Lumen is new and not signed yet, so Windows does not know it.

To open it anyway, click **More info**, then **Run anyway**. Do this only with a file from this project's release page, and leave Windows Security on.

If Windows names a virus or a threat, that is something else: do not open the file, and please [open an issue](https://github.com/harisankar-work/lumen/issues).

The source is all here, and the SHA-256 of the file is in the release notes, so you can check your download:

```powershell
Get-FileHash .\Lumen.exe
```

## Use

- **Search:** `Alt + Space`. If another program already uses that, Lumen takes `Ctrl + Space` or `Ctrl + Alt + Space`.
- **Keep an app in the Dock:** right-click it in the Dock, in Search or in **All apps**, then **Keep in Dock**. Do it again to take it out. You can also drag a program or a shortcut onto the Dock.
- **Quick Look:** select a file and press `Space`. `Esc` closes it.
- **Task manager:** in the menu under the sun icon, or open `Lumen.exe` a second time.
- **Battery card:** click the battery. Right-click it for the Windows power settings.
- **Music:** click the song in the bar. Drag the progress bar to move in the song.
- **Keyboard language:** click it in the bar. It shows only if Windows has more than one keyboard set up.
- **Do Not Disturb and Keep awake:** in Control Centre. Keep awake stops the screen and the PC from sleeping on their own until you turn it off or quit Lumen. Closing the lid still puts a laptop to sleep.
- **Who uses the microphone or camera:** click the dot in the bar.
- **Dock on another screen:** hold the pointer at the bottom edge of that screen for a moment.
- **In full screen:** the bar is hidden. Rest the pointer at the upper edge for a moment and it slides down.
- **Hide the bar all the time:** sun icon, then **Always hide the top bar until needed**.
- **Hide the Dock:** sun icon, then **Always hide the Dock until needed**. Without the tick it always stays, and maximised windows end above it.
- **Start with Windows:** sun icon, then **Start Lumen with Windows**. This makes a sign-in task called `Lumen`; clicking it again removes the task.
- **Turn the glass off:** sun icon, then **Glass**. Everything becomes solid and plain.
- **Quit:** sun icon, then **Quit Lumen, back to Windows taskbar**. It is also in the menu when you right-click the empty part of the top bar or the dock's own buttons, or type "quit" in Search.

## Remove

Quit Lumen, delete `Lumen.exe` (or run `winget uninstall harisankar-work.Lumen` if you installed it with winget), and delete the folder `%LOCALAPPDATA%\Lumen`, which holds its settings and battery history. If you turned on starting with Windows, turn that off first.

## Code signing policy

Lumen is not signed yet. [This page](CODE_SIGNING.md) says how signing will work, who is responsible, and what Lumen does with your data: it sends nothing anywhere on its own.

## If something goes wrong

Lumen takes the place of the Windows taskbar while it runs. To have both, click **Hide the Windows taskbar** in the sun menu to remove the tick. A small helper watches over it and brings the taskbar back when Lumen quits, crashes or is force-closed. If Lumen freezes, the helper closes it and the taskbar is back in about 15 seconds.

If the taskbar ever stays away, open Lumen and quit it, or run:

```powershell
.\Lumen.exe --restore
```

## Good to know

- Made for Windows 11 and tested on one laptop (2880 x 1800 at 200%). Second screens were tested only with two simulated screens of different sizes, not yet with a real monitor.
- Uses about 40 to 45 MB of memory when idle.
- The music player can move only in songs whose player allows it.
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

The glass is drawn with three MIT-licensed crates from [Smooth](https://github.com/fursonek/smooth); see [NOTICE.md](NOTICE.md). All other parts are in [CREDITS.txt](CREDITS.txt), which is also in the app. The battery card was inspired by the design of [BatteryHub](https://github.com/ferloom/Wireless-Device-Battery-Monitor); none of its code is used.

Lumen is an independent project. It is not connected with, or approved by, Apple or Microsoft. Product names belong to their owners.

## Licence

[MIT](LICENSE). The crates in `vendor/` keep their own licences, which are in their folders.
