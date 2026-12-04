# Refreshing the README screenshots

The four images in `docs/screens/` are captured from the real app with a
debug-only capture affordance, so a refresh needs no clicking:

| File | Page | Palette | Engine |
|---|---|---|---|
| `overview.png` | overview | dark | prototype (seeded demo data) |
| `sessions-light.png` | sessions | light | prototype |
| `settings-light.png` | settings | light | prototype |
| `live.png` | live tile | dark | **live** — a real agent session |

The hooks live in `main.rs` under `#[cfg(debug_assertions)]` and are
compiled out of release binaries:

- `UCAL_SHOT_PAGE=overview|sessions|activity|agents|projects|profiles|settings|live`
  pins the page every frame, so the capture does not have to navigate.
- `UCAL_SHOT_LIGHT=1` forces the light palette for the frame.

## Capturing the three static shots

```powershell
# from the repo root; keeps the state dir disposable
cargo build -p ucal-app
$tmp = New-Item -ItemType Directory (Join-Path $env:TEMP ("ucal-shots-" + [guid]::NewGuid()))
$env:LOCALAPPDATA = $tmp
$env:UCAL_ENGINE = "prototype"
$env:UCAL_SHOT_PAGE = "overview"
Start-Process -FilePath ".\target\debug\ucal-app.exe"
Start-Sleep -Seconds 7
.\artifacts\screens\shot.ps1 -Out overview.png
Stop-Process -Name ucal-app

$env:UCAL_SHOT_LIGHT = "1"
$env:UCAL_SHOT_PAGE = "sessions"
Start-Process -FilePath ".\target\debug\ucal-app.exe"
Start-Sleep -Seconds 7
.\artifacts\screens\shot.ps1 -Out sessions-light.png
Stop-Process -Name ucal-app

$env:UCAL_SHOT_PAGE = "settings"
Start-Process -FilePath ".\target\debug\ucal-app.exe"
Start-Sleep -Seconds 7
.\artifacts\screens\shot.ps1 -Out settings-light.png
Stop-Process -Name ucal-app
Remove-Item Env:UCAL_SHOT_LIGHT, Env:UCAL_SHOT_PAGE, Env:UCAL_ENGINE
Copy-Item overview.png, sessions-light.png, settings-light.png ..\..\docs\screens\
```

`shot.ps1` captures via `PrintWindow`, so the window does not have to stay
unobstructed; it moves the window to (0,0) and makes it topmost for the
capture, then puts it back.

## Capturing live.png

`live.png` shows a real agent session in a maximized tile, and that cannot be
faked: launch the app against your real workspace (plain `LOCALAPPDATA`, live
engine default), start an agent from the UI, maximize the tile, then run
`.\artifacts\screens\shot.ps1 -Out live.png`. Do not set `UCAL_SHOT_PAGE`
unless you want the page pinned; navigating to the Live canvas by hand keeps
the session state natural.

## Notes

- The prototype engine seeds demo data on purpose: the docs show the design,
  not anybody's real sessions.
- Terminal tiles stay dark in both palettes — that is the design, not an
  omission of the capture.
- If a shot comes out black, the window was likely minimized when captured;
  `shot.ps1` restores it, but a retry usually fixes a race.
