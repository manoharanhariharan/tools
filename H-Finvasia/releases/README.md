# Released builds

Committed, ready-to-run builds for H-Finvasia. `BUILD.txt` records the source
commit, toolchain and build time for the current build, and `SHA256SUMS.txt`
covers every executable in this folder.

## Current

| File | Kind | Size | SHA-256 |
| --- | --- | ---: | --- |
| `h-finvasia-v26.12.01.4.exe` | **desktop app** (double-click) | 24714752 | `121efbb9c9069dd42a4cf44e68c2f7b5d8d118ee41c6571b5b3d760da587ec80` |
| `h-finvasia-cli-v26.12.01.4.exe` | headless CLI | 10588672 | `1db91843097cea3e103625171cfc2964f2cb5de3922d68a238d2dc2938ff587c` |

## Running the desktop app

Double-click `h-finvasia-v26.12.01.4.exe`. It loads the instrument master from the local
MongoDB (`STOCK.FINVASIA_SYMBOL`) and falls back to a bundled sample when Mongo
is unavailable. It restores the last watch list and connects live when a valid
stored session exists.

## Running the CLI

```powershell
.\h-finvasia-cli-v26.12.01.4.exe doctor
.\h-finvasia-cli-v26.12.01.4.exe master stats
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
