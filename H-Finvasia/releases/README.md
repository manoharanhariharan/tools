# Released builds

Committed, ready-to-run builds for H-Finvasia. `BUILD.txt` records the source
commit, toolchain and build time for the current build, and `SHA256SUMS.txt`
covers every executable in this folder.

## Current

| File | Kind | Size | SHA-256 |
| --- | --- | ---: | --- |
| `h-finvasia-v26.12.01.5.exe` | **desktop app** (double-click) | 24640512 | `48555e3d7e08622c02f6aa6039a35a7eab1585d024c8e0399a9d2a10e72855b2` |
| `h-finvasia-cli-v26.12.01.5.exe` | headless CLI | 10588672 | `7985ed6c4a4047239d86469574682e7b5f302897ab9fa01a996692f02c4fbe24` |

## Running the desktop app

Double-click `h-finvasia-v26.12.01.5.exe`. It loads the instrument master from the local
MongoDB (`STOCK.FINVASIA_SYMBOL`) and falls back to a bundled sample when Mongo
is unavailable. It restores the last watch list and connects live when a valid
stored session exists.

## Running the CLI

```powershell
.\h-finvasia-cli-v26.12.01.5.exe doctor
.\h-finvasia-cli-v26.12.01.5.exe master stats
```

`master` needs a local MongoDB (`FV_MONGO_URI`, default
`mongodb://127.0.0.1:27017`); `doctor`, `replay` and `bench` do not.

## Older files

Only the current desktop and CLI executables are kept. Older release binaries are
pruned on each publish and are not restored.

## Adding a build

```powershell
.\scripts\release.ps1
```
