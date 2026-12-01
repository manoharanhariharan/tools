# Released builds

Committed, ready-to-run builds for H-Finvasia. `BUILD.txt` records the source
commit, toolchain and build time for the current build, and `SHA256SUMS.txt`
covers every executable in this folder.

## Current

| File | Kind | Size | SHA-256 |
| --- | --- | ---: | --- |
| `h-finvasia-v26.12.01.3.exe` | **desktop app** (double-click) | 24082432 | `26e6326a001e6cd05da97f9645486891ab341368685b5feb8acdac4fc499d70f` |
| `h-finvasia-cli-v26.12.01.3.exe` | headless CLI | 10588672 | `6e1df03fba546c255d3cf42273809baa76a76eb971b57d9c01f82a70d436ba21` |

## Running the desktop app

Double-click `h-finvasia-v26.12.01.3.exe`. It loads the instrument master from the local
MongoDB (`STOCK.FINVASIA_SYMBOL`) and falls back to a bundled sample when Mongo
is unavailable. It restores the last watch list and connects live when a valid
stored session exists.

## Running the CLI

```powershell
.\h-finvasia-cli-v26.12.01.3.exe doctor
.\h-finvasia-cli-v26.12.01.3.exe master stats
```

`master` needs a local MongoDB (`FV_MONGO_URI`, default
`mongodb://127.0.0.1:27017`); `doctor`, `replay` and `bench` do not.

## A note on older files

`h-finvasia-v*.exe` builds **before** `v26.12.01.3` were CLI-only (the UI did not
exist yet). From `v26.12.01.3` the unqualified name is the desktop app and the CLI
is suffixed `-cli`.

## Adding a build

```powershell
.\scripts\release.ps1
```
