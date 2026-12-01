# Released builds

Committed, ready-to-run builds for H-Finvasia. `BUILD.txt` records the source
commit, toolchain and build time for the current build, and `SHA256SUMS.txt`
covers every executable in this folder.

## Current

| File | Kind | Size | SHA-256 |
| --- | --- | ---: | --- |
| `h-finvasia-v26.12.01.2.exe` | **desktop app** (double-click) | 23904256 | `89295a8f7d5cfbd1b292bec19dd758d48a14f12f25d8e9fa200b5e5041c08d06` |
| `h-finvasia-cli-v26.12.01.2.exe` | headless CLI | 10588672 | `5f4df81c31eac69e95a0422c82a51b78176d7478ff6f2f1509aeb9725f1c0173` |

## Running the desktop app

Double-click `h-finvasia-v26.12.01.2.exe`. It loads the instrument master from the local
MongoDB (`STOCK.FINVASIA_SYMBOL`) and falls back to a bundled sample when Mongo
is unavailable. It restores the last watch list and connects live when a valid
stored session exists.

## Running the CLI

```powershell
.\h-finvasia-cli-v26.12.01.2.exe doctor
.\h-finvasia-cli-v26.12.01.2.exe master stats
```

`master` needs a local MongoDB (`FV_MONGO_URI`, default
`mongodb://127.0.0.1:27017`); `doctor`, `replay` and `bench` do not.

## A note on older files

`h-finvasia-v*.exe` builds **before** `v26.12.01.2` were CLI-only (the UI did not
exist yet). From `v26.12.01.2` the unqualified name is the desktop app and the CLI
is suffixed `-cli`.

## Adding a build

```powershell
.\scripts\release.ps1
```
