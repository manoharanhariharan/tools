# Released builds

Committed, ready-to-run builds for H-Finvasia. `BUILD.txt` records the source
commit, toolchain and build time for the current build, and `SHA256SUMS.txt`
covers every executable in this folder.

## Current

| File | Kind | Size | SHA-256 |
| --- | --- | ---: | --- |
| `h-finvasia-v26.11.30.2.exe` | **desktop app** (double-click) | 23904256 | `a6814041e407575f8370782f4843a6a1d9bae924ae27e03fb79dfcb79c61f9fe` |
| `h-finvasia-cli-v26.11.30.2.exe` | headless CLI | 10588672 | `bcbcf853448c5717f30082ef073244e8c1b1914f412f17402185f89d970de559` |

## Running the desktop app

Double-click `h-finvasia-v26.11.30.2.exe`. It loads the instrument master from the local
MongoDB (`STOCK.FINVASIA_SYMBOL`) and falls back to a bundled sample when Mongo
is unavailable. It restores the last watch list and connects live when a valid
stored session exists.

## Running the CLI

```powershell
.\h-finvasia-cli-v26.11.30.2.exe doctor
.\h-finvasia-cli-v26.11.30.2.exe master stats
```

`master` needs a local MongoDB (`FV_MONGO_URI`, default
`mongodb://127.0.0.1:27017`); `doctor`, `replay` and `bench` do not.

## A note on older files

`h-finvasia-v*.exe` builds **before** `v26.11.30.2` were CLI-only (the UI did not
exist yet). From `v26.11.30.2` the unqualified name is the desktop app and the CLI
is suffixed `-cli`.

## Adding a build

```powershell
.\scripts\release.ps1
```
