# Agent Guidelines

## Git workflow
- Work directly on `main`; push every change to `main`.
- One commit per fix or feature — never bundle unrelated changes.
- Write clear commit messages describing the fix or feature.

## Documentation
- Update docs with every fix or feature: `README.md`, `CHANGELOG.md`, and `docs/` as relevant.
- Docs changes go in the same commit as the code they describe.

## Quality gates
- Run `cargo fmt -- --check`, `cargo clippy --locked --all-targets -- -D warnings`,
  `cargo test --locked` and `cargo deny check` before pushing.
- Every fix or feature keeps its unit tests passing; new behavior gets tests.

## Release task
- After a feature is implemented and verified, run:
  `.\scripts\release.ps1 -Message "<type>(h-desktop-search): <summary>"`.
- The task runs the quality gates, commits source, builds the portable
  `H-DesktopSearch.exe`, publishes it under `publish/` as
  `h-desktop-search-vYY.MM.DD.N.exe`, commits the release (pushing when a remote
  is available) and updates `BUILD.txt` and `SHA256SUMS.txt`.
- Do not leave a completed feature only in the working tree. If the task cannot
  push, report the exact failure and leave the local commits/artifacts intact.
