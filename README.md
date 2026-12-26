![Yugen, a calm desktop for Windows](pictures/poster.jpg)

# Yugen

A calm desktop for Windows in liquid and frosted glass: widgets behind your windows, a quick search, a bar in place of the taskbar, a Start menu, a dynamic island and live wallpapers. One small program, written in Rust, without a browser inside.

![The desktop with widgets, the island and the bar](pictures/desktop.jpg)

## Get it

1. Download `yugen.exe` from [Releases](https://github.com/sharknado55/yugen/releases/latest).
2. Put it where it can stay and open it. There is nothing to install.
3. Windows may warn you, because the program is not signed. Choose **More info**, then **Run anyway**.

It needs Windows 10 (22H2) or Windows 11, 64 bit. It was built and tested on Windows 10; Windows 11 has not been tested yet.

## What it does

- **Widgets:** clock and focus, to-do list, weather, timer, water, calendar, routine, notes, music, system, photo, countdown and more. Hold one to move it, drag its corner to resize it.
- **Search:** Alt + Space finds apps, files and settings, or searches the web.
- **Bar:** at the bottom, top, left or right. Your apps, window previews, music with waves, tray icons, battery, Wi-Fi, sound and brightness. Drag parts around, or let it hide itself.
- **Start menu:** opens with the Windows key. Pinned apps, folders, most used and all apps.
- **Dynamic island:** music with lyrics, timer, volume, charging, and a shelf for files and everything you copy.
- **Wallpapers:** fourteen pictures, twelve moving ones from [Afterglow](https://sharknado55.github.io/afterglow/), your own video, or the one from Lively Wallpaper.
- **Four materials:** liquid glass that bends the real windows behind it, frosted glass, flat Material and none. Colours, blur, rounding, fonts and icons can be changed.
- **Setups:** ready-made desktops, and your own to save and share.
- **Touch:** scroll with a finger, hold for the menu.
- **Games:** everything stands still while a game runs.

![The Start menu](pictures/start.jpg)

## Good to know

- The bar only hides the taskbar of Windows. Explorer keeps running, and the taskbar comes back when Yugen quits, crashes or is closed by force.
- Your settings are in `%APPDATA%\Yugen`. What you copy is kept in memory only; just what you pin is saved.
- There is no account and no tracking. Yugen goes online for the weather and the search for cities, and for lyrics if you switch them on.
- To remove it, choose **Quit Yugen** in Settings, then delete `yugen.exe` and that folder. If it starts with Windows, switch that off first.

## Build it

With [Rust](https://rustup.rs) on Windows:

```
cargo build --release
```

The shaders are compiled by the `d3dcompiler_47.dll` that comes with Windows, so no SDK is needed.

## Thanks

Weather by [Open-Meteo](https://open-meteo.com), city names by [GeoNames](https://www.geonames.org), lyrics by [LRCLIB](https://lrclib.net) and NetEase. The licences of the fonts and icons are in [`assets/licences`](assets/licences).

Made by [sharknado55](https://github.com/sharknado55). Free software under the [GPL-3.0](LICENSE).
