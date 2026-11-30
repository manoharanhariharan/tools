# Released builds

Committed, ready-to-run builds for H-Finvasia. `BUILD.txt` records the source
commit, toolchain and build time for the current build, and `SHA256SUMS.txt`
covers every executable in this folder.

## Current

| File | Kind | Size | SHA-256 |
| --- | --- | ---: | --- |
| `h-finvasia-v26.11.30.1.exe` | **desktop app** (double-click) | 23904256 | `f9c80cfefca8f9f6fba3d3e026dd6df3a2c101ca76218175fe78689f5891cc4d` |
| `h-finvasia-cli-v26.11.30.1.exe` | headless CLI | 10588672 | `2aae15da0b9dd496bba05a351784a892b5e17d400abd1ccade6fd095dc64cf72` |

## Running the desktop app

Double-click `h-finvasia-v26.11.30.1.exe`. It loads the instrument master from the local
MongoDB (`STOCK.FINVASIA_SYMBOL`) and falls back to a bundled sample when Mongo
is unavailable. It restores the last watch list and connects live when a valid
stored session exists.

## Running the CLI

```powershell
.\h-finvasia-cli-v26.11.30.1.exe doctor
.\h-finvasia-cli-v26.11.30.1.exe master stats
```

`master` needs a local MongoDB (`FV_MONGO_URI`, default
`mongodb://127.0.0.1:27017`); `doctor`, `replay` and `bench` do not.

## A note on older files

`h-finvasia-v*.exe` builds **before** `v26.11.30.1` were CLI-only (the UI did not
exist yet). From `v26.11.30.1` the unqualified name is the desktop app and the CLI
is suffixed `-cli`.

## Adding a build

```powershell
.\scripts\release.ps1
```
