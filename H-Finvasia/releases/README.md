# Released builds

Committed, ready-to-run builds for H-Finvasia. `BUILD.txt` records the source
commit, toolchain and build time for the current build, and `SHA256SUMS.txt`
covers every executable in this folder.

## Current

| File | Kind | Size | SHA-256 |
| --- | --- | ---: | --- |
| `h-finvasia-v26.12.01.6.exe` | **desktop app** (double-click) | 24662528 | `b4bf5b47413fa2c5d84ce53bc17b1efbb2ac897c2768cf33b9fd26a9f3d14307` |
| `h-finvasia-cli-v26.12.01.6.exe` | headless CLI | 10588672 | `0b75895dbcec96ac81b94bde0b314cf41e3fe36d624505747f455c864d0140f7` |

## Running the desktop app

Double-click `h-finvasia-v26.12.01.6.exe`. It loads the instrument master from the local
MongoDB (`STOCK.FINVASIA_SYMBOL`) and falls back to a bundled sample when Mongo
is unavailable. It restores the last watch list and connects live when a valid
stored session exists.

## Running the CLI

```powershell
.\h-finvasia-cli-v26.12.01.6.exe doctor
.\h-finvasia-cli-v26.12.01.6.exe master stats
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
