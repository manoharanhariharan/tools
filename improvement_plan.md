# Monorepo Engineering Review & Trackable Task Plan

> [!NOTE]
> **Plan-only document:** Every action item below has a unique **Task ID** (`T1.1`–`T5.2`) so progress can be monitored and specific tasks can be referenced or executed by ID.

## Goal Description

Execute a targeted hygiene, licensing, documentation, CI, and modularization pass across the four projects in `tools` (`h-compare`, `H-Finvasia`, `H-Remote`, and `workplace`):

1. **Release binaries & clutter:** Keep only the latest portable `.exe` per tool in `publish/` / `releases/`, prune superseded `H-Remote/release/` builds, and remove stray `*.log` files and root `H-Finvasia/*.png` screenshots (preserving ignored runtime profile data).
2. **Licensing:** Align all four projects to **MIT** / **MIT OR Apache-2.0**.
3. **Scope:** Apply all targeted fixes (docs, `build.rs`, encoding/mojibake, `H-Finvasia` test gate, root `README.md`, root `.github/workflows/ci.yml`) **and** split the three largest monolith files (`H-Finvasia/src-tauri/src/main.rs`, `H-Remote/src-tauri/src/commands.rs`, `H-Remote/ui/src/lib/ipc/mock.ts`).

---

## Task Progress Tracker

| ID | Phase | Task | Depends On | Status |
| --- | --- | --- | --- | --- |
| `T1.1` | Root & Hygiene | Create root `README.md` | — | `[ ]` Todo |
| `T1.2` | Root & Hygiene | Add root `.github/workflows/ci.yml` for all 4 projects | — | `[ ]` Todo |
| `T1.3` | Root & Hygiene | Prune old `.exe` in `H-Remote/publish/` & update checksums/README | — | `[ ]` Todo |
| `T1.4` | Root & Hygiene | Prune old builds in `H-Remote/release/` (keep latest `v26.11.26.4`) | — | `[ ]` Todo |
| `T1.5` | Root & Hygiene | Remove stray `H-Remote/*.log` and root `H-Finvasia/*.png` screenshots | — | `[ ]` Todo |
| `T2.1` | `h-compare` | Add `license = "MIT"` to `h-compare/Cargo.toml` | — | `[ ]` Todo |
| `T2.2` | `h-compare` | Fix `.git/HEAD` / `.git/index` paths in `h-compare/build.rs` | — | `[ ]` Todo |
| `T2.3` | `h-compare` | Update stale Architecture & Limits sections in `h-compare/README.md` | — | `[ ]` Todo |
| `T2.4` | `h-compare` | Run `h-compare` verification gates (`fmt`, `clippy`, `test`) | `T2.1`–`T2.3` | `[ ]` Todo |
| `T3.1` | `H-Finvasia` | Change `license` to `"MIT"` in `H-Finvasia` & `src-tauri` `Cargo.toml` | — | `[ ]` Todo |
| `T3.2` | `H-Finvasia` | Fix UTF-8/Windows-1252 mojibake in `main.rs`, `release.ps1`, `fv-features.md` | — | `[ ]` Todo |
| `T3.3` | `H-Finvasia` | Reconcile `FV_CRED_FILE` vs disk-creds contradiction in `README.md` | — | `[ ]` Todo |
| `T3.4` | `H-Finvasia` | Add `cargo test` gate for `src-tauri` in `H-Finvasia/scripts/release.ps1` | `T3.2` | `[ ]` Todo |
| `T3.5` | `H-Finvasia` | Split `H-Finvasia/src-tauri/src/main.rs` (2,373 lines) into modules | `T3.2` | `[ ]` Todo |
| `T3.6` | `H-Finvasia` | Run `H-Finvasia` verification gates (workspace + `src-tauri` + UI) | `T3.1`–`T3.5` | `[ ]` Todo |
| `T4.1` | `H-Remote` | Fix placeholder `repository` URL in `Cargo.toml` & spec note in `README.md` | — | `[ ]` Todo |
| `T4.2` | `H-Remote` | Update `H-Remote/scripts/release.ps1` to prune superseded `publish/*.exe` | `T1.3` | `[ ]` Todo |
| `T4.3` | `H-Remote` | Split `H-Remote/src-tauri/src/commands.rs` (2,892 lines) into modules | — | `[ ]` Todo |
| `T4.4` | `H-Remote` | Split `H-Remote/ui/src/lib/ipc/mock.ts` (2,041 lines) into modules | — | `[ ]` Todo |
| `T4.5` | `H-Remote` | Run `H-Remote` verification gates (workspace + `npm run verify`) | `T4.1`–`T4.4` | `[ ]` Todo |
| `T5.1` | `workplace` & Final | Run `workplace` baseline gates (`fmt`, `clippy`, `cargo test`, `npm test`) | — | `[ ]` Todo |
| `T5.2` | `workplace` & Final | Audit final `git status` and produce completion walkthrough | `T1.1`–`T5.1` | `[ ]` Todo |

---

## Detailed Task Breakdown

### Phase 1 — Monorepo Root & Clutter Cleanup

- [ ] **`T1.1` — Create root `README.md`**
  - **Target:** `README.md` (new)
  - **Work:** Summarize the four tools (`h-compare`, `H-Finvasia`, `H-Remote`, `workplace`), toolchain prerequisites, per-project test commands, and licensing.
- [ ] **`T1.2` — Add monorepo root CI workflow**
  - **Target:** `.github/workflows/ci.yml` (new)
  - **Work:** Add path-filtered jobs running `fmt`, `clippy`, `cargo test`, and UI checks for each project from the monorepo root. Keep `H-Remote/.github/workflows/` intact per [H-Remote/docs/TESTING.md](H-Remote/docs/TESTING.md#L136-L139).
- [ ] **`T1.3` — Prune superseded binaries in `H-Remote/publish/`**
  - **Targets:** `H-Remote/publish/h-remote-v26.11.26.3.exe`, [H-Remote/publish/SHA256SUMS.txt](H-Remote/publish/SHA256SUMS.txt), [H-Remote/publish/README.md](H-Remote/publish/README.md)
  - **Work:** Remove `h-remote-v26.11.26.3.exe` (keep `h-remote-v26.11.26.4.exe`) and update `SHA256SUMS.txt` and `publish/README.md`. Preserve ignored runtime profile files (`hremote.db`, `hremote.json`, `.locality/`, `.icons/`, `Protocols/`, `runners/`).
- [ ] **`T1.4` — Prune old local builds in `H-Remote/release/`**
  - **Target:** `H-Remote/release/`
  - **Work:** Remove superseded `v26.11.22.*`–`v26.11.26.3` installers/binaries, keeping only the latest `v26.11.26.4` tag directory.
- [ ] **`T1.5` — Remove stray logs and root development screenshots**
  - **Targets:** `H-Remote/*.log`, `H-Remote/1-remote-export.json` (verify unreferenced first), `H-Finvasia/baseline-*.png`, `H-Finvasia/layout-v*.png`.

---

### Phase 2 — `h-compare`

- [ ] **`T2.1` — Add `MIT` license to `Cargo.toml`**
  - **Target:** [h-compare/Cargo.toml](h-compare/Cargo.toml)
  - **Work:** Add `license = "MIT"` under `[package]`.
- [ ] **`T2.2` — Fix monorepo `.git` tracking in `build.rs`**
  - **Target:** [h-compare/build.rs](h-compare/build.rs#L8-L9)
  - **Work:** Emit `cargo:rerun-if-changed=../.git/HEAD` and `../.git/index` when `.git` sits at the monorepo root (falling back to `.git/...` if standalone).
- [ ] **`T2.3` — Sync `h-compare/README.md` with implemented code**
  - **Target:** [h-compare/README.md](h-compare/README.md#L304-L336)
  - **Work:** Update `## Architecture` (`src/app.rs` → `src/app/` submodules, `src/actions.rs`, `src/diff_common.rs`, `src/ui/csv_view/`, `src/ui/text_view/`) and remove contradictory lines in `## Limits` denying hex view and image comparison.
- [ ] **`T2.4` — Verify `h-compare`**
  - **Commands:** `cargo fmt -- --check`, `cargo clippy --all-targets -- -D warnings`, `cargo test`

---

### Phase 3 — `H-Finvasia`

- [ ] **`T3.1` — Align `H-Finvasia` licenses to `MIT`**
  - **Targets:** [H-Finvasia/Cargo.toml](H-Finvasia/Cargo.toml), [H-Finvasia/src-tauri/Cargo.toml](H-Finvasia/src-tauri/Cargo.toml)
  - **Work:** Change `license = "proprietary"` to `license = "MIT"`.
- [ ] **`T3.2` — Normalize mojibake encoding**
  - **Targets:** [H-Finvasia/src-tauri/src/main.rs](H-Finvasia/src-tauri/src/main.rs#L9), [H-Finvasia/scripts/release.ps1](H-Finvasia/scripts/release.ps1#L184), [H-Finvasia/fv-features.md](H-Finvasia/fv-features.md)
  - **Work:** Replace Windows-1252/UTF-8 double-encoded sequences with clean UTF-8 characters.
- [ ] **`T3.3` — Reconcile credential documentation in `README.md`**
  - **Target:** [H-Finvasia/README.md](H-Finvasia/README.md#L294-L314)
  - **Work:** Resolve the contradiction between `FV_CRED_FILE` (`fv-cred.json` on disk) and "No credentials are read from disk."
- [ ] **`T3.4` — Add `src-tauri` test gate to `release.ps1`**
  - **Target:** [H-Finvasia/scripts/release.ps1](H-Finvasia/scripts/release.ps1#L138-L146)
  - **Work:** Add `Invoke-Step "cargo test (src-tauri)" { cargo test }` alongside `fmt` and `clippy`.
- [ ] **`T3.5` — Modularize `H-Finvasia/src-tauri/src/main.rs`**
  - **Target:** [H-Finvasia/src-tauri/src/main.rs](H-Finvasia/src-tauri/src/main.rs) (2,373 lines)
  - **Work:** Extract `state.rs`, `feed.rs`, `trailing.rs`, and `commands.rs` while keeping all command names, events, and unit tests intact.
- [ ] **`T3.6` — Verify `H-Finvasia`**
  - **Commands:** `cargo fmt --all -- --check`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo test --workspace`, `src-tauri` `fmt`/`clippy`/`test`, `npm run verify`

---

### Phase 4 — `H-Remote`

- [ ] **`T4.1` — Fix metadata & broken spec path notes**
  - **Targets:** [H-Remote/Cargo.toml](H-Remote/Cargo.toml#L23), [H-Remote/README.md](H-Remote/README.md#L4)
  - **Work:** Replace `https://example.invalid/h-remote` and clarify `../1Remote/feature-rdm.md` as an external upstream reference.
- [ ] **`T4.2` — Prune older `publish/*.exe` in `release.ps1`**
  - **Target:** [H-Remote/scripts/release.ps1](H-Remote/scripts/release.ps1#L202-L217)
  - **Work:** Remove older `h-remote-v*.exe` files in `publish/` when publishing a new version, keeping `SHA256SUMS.txt` and `publish/README.md` scoped to the current build.
- [ ] **`T4.3` — Split `H-Remote/src-tauri/src/commands.rs`**
  - **Target:** [H-Remote/src-tauri/src/commands.rs](H-Remote/src-tauri/src/commands.rs) (2,892 lines)
  - **Work:** Convert into `src-tauri/src/commands/` (`mod.rs`, `catalog.rs`, `sessions.rs`, `files.rs`, `vault.rs`, `settings.rs`, `sources.rs`, `diagnostics.rs`) re-exporting all `#[tauri::command]` functions transparently.
- [ ] **`T4.4` — Split `H-Remote/ui/src/lib/ipc/mock.ts`**
  - **Target:** [H-Remote/ui/src/lib/ipc/mock.ts](H-Remote/ui/src/lib/ipc/mock.ts) (2,041 lines)
  - **Work:** Split into `ui/src/lib/ipc/mock/` (`state.ts`, `catalog.ts`, `sessions.ts`, `files.ts`, `vault.ts`, `settings.ts`, `index.ts`) preserving the public mock IPC interface and Playwright E2E compatibility.
- [ ] **`T4.5` — Verify `H-Remote`**
  - **Commands:** `cargo fmt --all -- --check`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo test --workspace`, `npm run verify` (plus `npm run test:e2e` if Chromium/Playwright is installed locally)

---

### Phase 5 — `workplace` & Final Integration

- [ ] **`T5.1` — Verify `workplace` baseline**
  - **Commands:** `cargo fmt -- --check`, `cargo clippy --all-targets -- -D warnings`, `cargo test`, `npm test`
- [ ] **`T5.2` — Final workspace check & walkthrough**
  - **Work:** Inspect `git status` across `tools`, confirm all task IDs `T1.1`–`T5.1` are complete, and write a completion summary.
