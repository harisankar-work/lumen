# Changelog

What changed in each version of Lumen, newest first.

## 0.3.8 (2 January 2027)

### Fixed
- **Quitting Lumen no longer waits for the graphics driver to tidy up.** On one PC with Intel graphics, Lumen crashed in that step after running for more than a day. The taskbar came back, but Lumen said that it had stopped because of a problem. It now saves everything, brings the taskbar back and ends at once.

### New
- **Ready for the Microsoft Store.** Lumen can now also run as a Store app, under the name Lumen Dock. It is not in the Store yet. For `Lumen.exe` nothing changes.

### To update
Quit Lumen, replace `Lumen.exe` with the new one, and open it once. Your settings and battery history stay.

## 0.3.7 (30 December 2026)

### Fixed
- **Lumen now opens on every Windows 11 PC.** Before, it needed a Microsoft file (`VCRUNTIME140.dll`) that a new PC may not have, and there it showed an error instead of opening. That part is now inside `Lumen.exe`, which is a little bigger for it: about 2 MB.

### To update
If Lumen already works for you, nothing else changes. Quit Lumen, replace `Lumen.exe` with the new one, and open it once. Your settings and battery history stay.

## 0.3.6 (30 December 2026)

### New
- **Keep in Dock from Search and All apps.** Right-click an app there and choose **Keep in Dock**. Before, you had to open the app first.

### To update
Quit Lumen, replace `Lumen.exe` with the new one, and open it once. Your settings and battery history stay.

## 0.3.5 (30 December 2026)

### Changed
- **Two new names.** The page with every app is now called **All apps**, and the glass switch is called **Glass**. They work as before.

### New
- **Credits and licences** in the sun menu shows everybody whose free work is part of Lumen.

### To update
Quit Lumen, replace `Lumen.exe` with the new one, and open it once. Your settings and battery history stay.

## 0.3.4 (27 December 2026)

### Better
- **Lumen comes up right after sign-in.** Windows opens its startup apps one after the other, and Lumen could be the last, half a minute after the desktop. It now has a sign-in task of its own and does not wait for the others. If **Start Lumen with Windows** was on, this changes by itself the first time you open the new version.

### Good to know
- Lumen is therefore no longer under "Startup apps" in Windows' Task Manager. To turn it off, use **Start Lumen with Windows** in the sun menu.
- The `Lumen.exe` of 0.3.3 was a test build by mistake. It does the same, but uses another internal name, so quit it before you open 0.3.4. Otherwise both run at once.

### To update
Quit Lumen, replace `Lumen.exe` with the new one, and open it once. Your settings and battery history stay.

## 0.3.3 (27 December 2026)

### Fixed
- **The Dock comes back when you turn off "Always hide the Dock until needed".** Before, it stayed hidden behind any window that reached the lower end of the screen. Now it stays in sight, and maximised windows end above it.

### Good to know
- To give apps the whole height of the screen, turn on **Always hide the Dock until needed** in the sun menu. The Dock then comes when the pointer touches the lower edge.

### To update
Quit Lumen, replace `Lumen.exe` with the new one, and open it. Your settings and battery history stay.

## 0.3.2 (27 December 2026)

### Better
- **Lumen now takes the place of the Windows taskbar from the first start.** Before, this was a setting that was off, so both were on the screen. The taskbar comes back when you quit Lumen. To have both, click **Hide the Windows taskbar** in the sun menu to remove the tick.

### To update
Quit Lumen, replace `Lumen.exe` with the new one, and open it. Your settings and battery history stay. If you kept the Windows taskbar on purpose, choose that once more.

## 0.3.1 (27 December 2026)

### New
- **The bar in full screen.** Rest the pointer at the upper edge for a moment and the bar slides down over the video or app, with volume, Wi-Fi, Bluetooth and everything else. Move away and it goes again.
- **Always hide the top bar until needed.** A new choice in the sun menu, off by default. Apps then use the whole height of the screen.

### Better
- In the dark theme, the glass stays readable over white pages. Before, white text lay on light grey.

### Good to know
- In a full-screen browser the bar covers the tabs while the pointer rests at the very top. Move down a little and it goes away.
- Not yet tested with games. The bar does not come while a game hides the pointer or has the screen to itself.

### To update
Quit Lumen, replace `Lumen.exe` with the new one, and open it. Your settings and battery history stay.

## 0.3.0 (27 December 2026)

### New
- **Music player.** The song that plays is in the bar. Click it for the cover, the buttons and a progress bar you can drag. Tested with Apple Music and with YouTube in Chrome and Edge.
- **Second screen.** Every screen gets its own bar. Hold the pointer at the bottom edge of a screen to bring the dock there. Menus, Search and All apps open on the screen you are using.
- **Keyboard language.** The bar shows it if you have more than one. Click it to switch.
- **Do Not Disturb.** A button in Control Centre that switches the Windows setting.
- **Keep awake.** A button in Control Centre that stops the screen and the PC from sleeping on their own. It ends when you quit Lumen.
- **Microphone and camera dot.** Orange means an app uses the microphone, green the camera. Click it to see which app.

### Good to know
- Second screens were tested with two simulated screens, not yet with a real monitor. If something looks wrong on yours, please open an issue.
- Closing the lid still puts a laptop to sleep, also with Keep awake on.

### To update
Quit Lumen, replace `Lumen.exe` with the new one, and open it. Your settings and battery history stay.

## 0.2.0 (27 December 2026)

### New
- **Turn the glass off.** Click the sun icon and choose **Glass**. Everything becomes solid and plain. Choose it again to bring the glass back.
- **Easier to quit.** **Quit Lumen, back to Windows taskbar** is now in the sun menu, in the menu of the empty part of the top bar, and in the menu of the dock's own buttons (Search, All apps, Task Manager and Recycle Bin). You can also type "quit" in Search.
- **A message after a crash.** If Lumen crashes or freezes, it tells you and offers to open again.

### Safer
- If Lumen freezes, it is closed and the Windows taskbar comes back in about 15 seconds. Before, the taskbar stayed hidden.
- The taskbar also comes back when Lumen is ended together with everything it started.
- If the helper that watches over Lumen is closed, a new one starts by itself.
- The taskbar is put back when you sign out or shut down.

### To update
Quit Lumen, replace `Lumen.exe` with the new one, and open it. Your settings and battery history stay.

## 0.1.0 (27 December 2026)

First release: menu bar, glass dock, Search, Task Manager, Control Centre, battery card, All apps, Quick Look and calendar.
