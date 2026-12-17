# UEF Kuopio Lunch Tray App

## Install / update

macOS (Terminal):

```bash
curl -fsSL https://raw.githubusercontent.com/veetir/uef-kuopio-lunch-tray/master/install.sh | bash
```

Windows (PowerShell):

```powershell
irm https://raw.githubusercontent.com/veetir/uef-kuopio-lunch-tray/master/install.ps1 | iex
```

## Supported restaurants

- Compass: Snellmania, Snellari, Canthia, Tietoteknia, Mediteknia, Caari
- Antell: Round, Highway
- Hyvä Huomen: Bioteknia
- Sorrento: Pranzeria

## Windows app

### Features

- Navigate restaurants with mouse wheel, header buttons, `Left/Right` (`A`/`D`), or number keys
- Toggle allergens, diet highlights, and price groups
- Windows 11 look that follows light/dark mode and your accent, or classic themes: dark, light, blue, green, amber, teletext ...
- Highlight favorite dishes
- Keeps the menu up to date on its own
- Run at startup

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="windows-tray/assets/windows-dark.png">
  <source media="(prefers-color-scheme: light)" srcset="windows-tray/assets/windows-light.png">
  <img src="windows-tray/assets/windows-light.png" alt="LunchTray on Windows" width="430">
</picture>

## macOS app

### Features

- Menu bar panel with today's menu, opening hours and a first-time setup
- Navigate restaurants with the arrows, `Left/Right`, number keys or by scrolling on the menu bar icon
- Choose which restaurants are shown and in what order
- Sort restaurants by walking distance from the one closest to you (© OpenStreetMap contributors)
- Toggle prices, diet labels and CO₂ emissions; nutrition and ingredients behind ⓘ
- Highlight favourite dishes and ingredients to watch for
- Keeps the menu up to date on its own
- Launch at login

Manual download: [GitHub Releases](https://github.com/veetir/uef-kuopio-lunch-tray/releases).

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="macos/assets/macos-dark.png">
  <source media="(prefers-color-scheme: light)" srcset="macos/assets/macos-light.png">
  <img src="macos/assets/macos-light.png" alt="Lunch Tray on macOS" width="430">
</picture>

## KDE Plasma widget

### Features

- Shows today's lunch in hover tooltip
- Language switch (`fi` / `en`)
- Configurable set of restaurants, favorite restaurant
- Mouse-wheel cycling on tray icon to switch restaurant instantly
- Middle-click icon to open restaurant web page

## Install / Update / Remove

Check Plasma version:

```bash
plasmashell --version
```

Clone once:

```bash
git clone https://github.com/veetir/uef-kuopio-lunch-tray.git
cd uef-kuopio-lunch-tray
```

Install (Plasma 6):

```bash
kpackagetool6 -t Plasma/Applet -i "$PWD/plasma6"
kbuildsycoca6
systemctl --user restart plasma-plasmashell.service
```

Upgrade existing install:

```bash
git pull
kpackagetool6 -t Plasma/Applet -u "$PWD/plasma6"
kbuildsycoca6
systemctl --user restart plasma-plasmashell.service
```

Remove:

```bash
kpackagetool6 -t Plasma/Applet -r compass-lunch
```

On Plasma 5, run the same commands but use `kpackagetool5` and `"$PWD/plasma5"` instead.

## Screenshot

<p>
  <img src="plasma6/docs/image.png" alt="Compass Lunch widget" width="49%" />
  <img src="plasma6/docs/settings.png" alt="Compass Lunch settings" width="49%" />
</p>

---

This project is not affiliated with or endorsed by the University of Eastern Finland or any listed restaurant operators.
