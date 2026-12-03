# LunchTray for Windows

Small system tray app for viewing UEF Kuopio campus lunch menus on Windows.

## What this app does

- Shows today's menu in a popup from the Windows tray, in a Windows 11 look
  or one of the classic themes
- Lets you choose which restaurants are shown, in what order, and switch
  between them
- Tints favourite dishes and ingredients you want to watch for
- Keeps the menu up to date on its own: at midnight, after the PC wakes,
  and hourly in the background; refresh by hand any time

## Download and start

1. Open the project's **GitHub Releases** page:  
   `https://github.com/veetir/uef-kuopio-lunch-tray/releases`
2. Download and extract the latest `LunchTray-windows-x64` ZIP.
3. Place `LunchTray.exe` in any folder (for example `Downloads` or `Apps`).
4. Double-click the `.exe` to start the app.

After launch, the app runs in the system tray (notification area), usually near the clock.

## If Windows shows a warning

Because the app is currently unsigned, Windows SmartScreen may show a warning on first run.

1. Click **More info**
2. Click **Run anyway**

Only do this for binaries downloaded from the official GitHub Releases page of this project.

## How to use it

- Left-click tray icon: open/close the menu popup
- Arrows in the popup, mouse wheel on the tray icon, or number keys 1–9 and 0:
  switch restaurant
- Drag-select text on a dish row: toggle it as a favourite highlight
- Gear in the popup, or right-click the tray icon or popup > Settings…: open
  Settings
- Right-click the tray icon or popup: refresh, Settings, and quit

## First-time setup

On first launch a short setup walks through the look, the restaurants you want
to see, prices, diet labels and highlights, menu layout, opening hours and
ingredients to watch for, with the language switch at the top of every step. Everything can be changed later in Settings, which
also has **Run first-time setup again**.

## Where your data is stored

- Settings: `%LOCALAPPDATA%\LunchTray\settings.json`
- Cache: `%LOCALAPPDATA%\LunchTray\cache\`
- Favorites: `%LOCALAPPDATA%\LunchTray\favorites.json`
- Custom themes: `%LOCALAPPDATA%\LunchTray\themes.json`

The `settings.json` key for the menu row layout is `lunch_item_display_mode`.
Supported values are `"classic"`, `"standard"`, and `"compact"`. New installs
default to `"classic"` with prices shown; upgraded installs without this key keep
the classic layout until changed in Settings.

The app creates `themes.json` on first run. Add custom themes there to show them
in Settings > Appearance with the classic look. Supported font presets are `"default"` (Segoe UI), `"classic"` (Tahoma),
`"web"` (Trebuchet MS), `"terminal"` (Consolas), `"rounded"` (Verdana), and
`"serif"` (Georgia). Bullet shapes are `"triangle"` (default),
`"square"`, `"diamond"`, `"bevel"`, and `"none"`.

Each theme also chooses how its edges are drawn:

- `"border"`: `"none"` (default), `"flat"`, `"raised"`, or `"sunken"`. The style
  applies to the popup frame and the header buttons together. Panels such as the
  ingredient details keep an outline under every style.
- `"border_color"`: hex color for `"flat"` borders. Defaults to `divider_color`.
- `"button_text_color"`: hex color for the header arrows and close mark.
  Defaults to `body_text_color`.
- `"shadow"`: `true` (default) or `false`.

To reset the app:

1. Quit the app from the tray menu.
2. Delete `%LOCALAPPDATA%\LunchTray\settings.json`.
3. Start the app again.

## Troubleshooting

- Tray icon not visible: click the hidden-icons arrow near the clock and pin the app.
- Menus look outdated: use refresh from the tray menu.
- Data looks broken or stale: quit the app, clear `%LOCALAPPDATA%\LunchTray\cache\`, and start again.

## Privacy and network

- The app fetches menu data from `lunch.veeti.dev`.
- No login or account is required.

## Development: rendering the popup to PNG

Debug and release builds can render the popup offscreen, without a tray icon or
a visible window, from whatever menus are in the cache:

```powershell
$env:LOCALAPPDATA = "$env:TEMP\lunchtray-dev-profile"   # keep your real settings out of it
.\tools\Write-MockLunchCache.ps1                         # stable mock menus for every restaurant
cargo run -- --render-png target\snapshots --themes all
```

This writes `target\snapshots\<theme>__<restaurant>.png` at the size the popup
would choose on this display. `--themes` takes `all` or a comma list and
defaults to the theme in settings; `--restaurants` takes a comma list of codes
and defaults to all. Nothing is fetched and no settings are written. Because it
skips the single-instance check, it runs alongside an installed copy.

## Uninstall

1. Quit the app from the tray menu.
2. Delete the `.exe`.
3. (Optional) Delete `%LOCALAPPDATA%\LunchTray\` to remove settings and cache.
