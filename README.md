<p align="center"><img src="pictures/desktop.jpg" alt="The desktop with Yugen: a clock with the current task, the dynamic island with music, weather, a to-do list, a timer, and the glass bar at the bottom"></p>

<h1 align="center">Yugen</h1>

<p align="center">A calm desktop for Windows, in liquid glass.<br>Widgets, a new taskbar and Start menu, a dynamic island and live wallpapers.</p>

<p align="center">
<a href="https://github.com/sharknado55/yugen/releases/latest/download/Yugen-Setup.exe"><img src="pictures/button-download.png" width="280" alt="Download for Windows"></a>
</p>

<p align="center">Free, for Windows 10 and 11. No ads, no account, no tracking.</p>

## Widgets behind your windows

<img src="pictures/widgets.jpg" alt="A clock, a calendar, a morning routine, a note, system meters, music, weather, water and a timer in glass on a red wallpaper">

Clock and focus, to-do list, weather, timer, water, calendar, routine, notes, music, system, photo, countdown and more. Drag one out of the list onto the desktop, or into the bar. Hold one to move it, drag its corner to resize it. Each one has its own options.

A right click on the desktop opens Yugen's menu, with sorting, new folder, display settings and the rest of what Windows has there. **More options** opens the menu of Windows itself.

## A bar where you want it

<img src="pictures/bar.jpg" alt="The same desktop four times, with the bar at the bottom, top, left and right">

It takes the place of the taskbar, at any edge of the screen: your apps, window previews, music with waves, tray icons, battery, Wi-Fi, sound and brightness. Drag its parts around, or let it hide itself.

## Start, and search

<img src="pictures/start.jpg" alt="The Start menu in glass, with a search field and pinned apps">

The Windows key opens the Start menu: pinned apps, folders, the ones you use most, and all the others from A to Z. **Alt + Space** finds apps, files and settings from anywhere, or searches the web.

## A dynamic island

<img src="pictures/island.jpg" alt="Three pages of the island: music, clipboard, and time with weather">

Music with lyrics, a timer, volume, brightness and charging at the top of the screen. You choose the page it opens on. It also keeps files you drop on it and everything you copy. What you copy stays in memory; only what you pin is saved.

## Glass that shows what is behind it

<img src="pictures/glass.jpg" alt="The same widgets in liquid glass, frosted glass and flat Material">

**Liquid** is clear and bends your wallpaper and the real windows behind it. **Frosted** is blurred. **Material** is flat. How far it bends, its shine, rainbow, blur and more have their own sliders. You can also turn it off.

## Wallpapers, still and moving

<img src="pictures/wallpapers.jpg" alt="The fourteen wallpapers: Ribbon, Silk, Verde, Petal, Drift, Strand, Dusk, Ember, Bloom, Tide, Lagoon, Dune, Pearl and Graphite">

Fourteen pictures come with Yugen, and twelve moving ones from [Afterglow](https://sharknado55.github.io/afterglow/). Or use your own video, or the one from Lively Wallpaper. Everything stands still while you play a game, and behind a maximized window if you like.

## Make it yours

<img src="pictures/settings.jpg" alt="The Look page in the settings, with the four materials and their sliders">

- **Your look:** accent colour, fonts (your own files too), icons, rounding, blur, and the size of nearly everything.
- **Setups:** six ready-made desktops. Save your own, and export or import them as a file.
- **Touch:** scroll with a finger, hold for the menu.

## Install

<img src="pictures/setup.jpg" alt="The setup window in glass with one Install button, and a page of the tour that asks for the look">

1. Download `Yugen-Setup.exe` from [Releases](https://github.com/sharknado55/yugen/releases/latest) and open it.
2. Windows may warn you, because the program is not signed. Choose **More info**, then **Run anyway**.
3. Choose **Install**. It is only for you, so no administrator is needed.
4. A short tour follows: the look, your widgets, the bar, the island and the weather. You can skip it, and take it again from the settings.

**To update,** open the newer `Yugen-Setup.exe`. Your settings stay.

**To remove it,** go to **Apps** in the settings of Windows and uninstall Yugen. You choose whether your settings go, too.

## Good to know

- Explorer keeps running. Yugen only hides the taskbar, and it comes back when Yugen quits, crashes or is closed by force.
- With the bar at the top, left or right, Yugen turns on "Automatically hide the taskbar" in Windows, so that no empty strip stays at the bottom. It turns that off again when it quits or the bar moves back.
- It was built and tested on Windows 10 (22H2, 64 bit). Windows 11 has not been tested yet.
- It is in English only, and does not work with screen readers yet.

## Privacy

There is no account and no tracking, and your settings stay on your PC. Yugen goes online for the weather and the search for cities, and for lyrics if you switch them on.

## Report a problem

Open an [issue](https://github.com/sharknado55/yugen/issues), or choose **Report a problem** in the settings.

## Build it

It is one small program in Rust, without a browser inside. With [Rust](https://rustup.rs) on Windows:

```
cargo build --release
```

The shaders are compiled by the `d3dcompiler_47.dll` that comes with Windows, so no SDK is needed.

## Thanks

Weather by [Open-Meteo](https://open-meteo.com), city names by [GeoNames](https://www.geonames.org), lyrics by [LRCLIB](https://lrclib.net) and NetEase. The licences of the fonts and icons are in [`assets/licences`](assets/licences).

<img src="pictures/poster.jpg" alt="Yugen, a calm desktop for Windows">

Made by [sharknado55](https://github.com/sharknado55). Free software under the [GPL-3.0](LICENSE).
