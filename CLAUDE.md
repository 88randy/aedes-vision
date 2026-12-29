# aedes-vision

Ovitrap traceability: assign, visit, receive, count, see results. Rust everywhere: Axum + SQLx + PostgreSQL, Leptos UI, Tauri Android app.

- Product and architecture: `docs/spec.md`. Read it before changing a flow or the data model.
- UI rules: `docs/ui.md`. Check every screen against it with a screenshot.

## Working here

- Write the failing test first, then the code.
- One issue and one PR per milestone. Code, commits and docs in English; UI copy in Mexican Spanish inside `t!`, with its English in `crates/words/en.txt`.
- Every business table carries `organization_id` and a row-level security policy, with a test proving another organization cannot read or write it.
- Records are corrected by voiding with a reason, not by update or delete.
- This repository is public: use invented data only, and keep secrets in `.env`.

## Checks

- Rust: `cargo fmt --check`, `cargo clippy --all-targets -- -D warnings`, `cargo test`
- Map glue and browser tests: `bun fmt --check`, `bun check`, `bun test`
