# Released builds

Committed, ready-to-run builds for H-Finvasia. `BUILD.txt` records the source
commit, toolchain and build time for the current build, and `SHA256SUMS.txt`
covers every executable in this folder.

## Current

| File | Kind | Size | SHA-256 |
| --- | --- | ---: | --- |
| `h-finvasia-v26.12.01.1.exe` | **desktop app** (double-click) | 23904256 | `b3d139ac35bf01e8fb5360c1352a29d820043a901da6ff0c22386b954a39d2d4` |
| `h-finvasia-cli-v26.12.01.1.exe` | headless CLI | 10588672 | `c7efbb1e4553e8d9760bfaab4489650dc0f44639e89336017823490b6989a4a8` |

## Running the desktop app

Double-click `h-finvasia-v26.12.01.1.exe`. It loads the instrument master from the local
MongoDB (`STOCK.FINVASIA_SYMBOL`) and falls back to a bundled sample when Mongo
is unavailable. It restores the last watch list and connects live when a valid
stored session exists.

## Running the CLI

```powershell
.\h-finvasia-cli-v26.12.01.1.exe doctor
.\h-finvasia-cli-v26.12.01.1.exe master stats
```

`master` needs a local MongoDB (`FV_MONGO_URI`, default
`mongodb://127.0.0.1:27017`); `doctor`, `replay` and `bench` do not.

## A note on older files

`h-finvasia-v*.exe` builds **before** `v26.12.01.1` were CLI-only (the UI did not
exist yet). From `v26.12.01.1` the unqualified name is the desktop app and the CLI
is suffixed `-cli`.

## Adding a build

```powershell
.\scripts\release.ps1
```
