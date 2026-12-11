# Contributing to SUPRABBYS

Thanks for helping improve SUPRABBYS. The project is early-stage: runtime
compatibility and NVIDIA acceleration claims require reproducible evidence.

## Development

- Keep `main` stable; develop each change on a focused feature branch.
- Rust backend code belongs in `backend/`. The desktop bridge lives in
  `frontend/src-tauri/`; React/TypeScript UI lives in `frontend/src/`.
- Do not add a button unless it calls an implemented backend action. Mark
  unsupported metrics and controls unavailable or incomplete.
- Never modify game files, circumvent anti-cheat, or manipulate HWID checks.
- Do not add privileged system modifications as automatic application actions.
- Keep runtime command arguments separate; do not compose shell strings from
  user input.
- Include runtime, image, GPU, driver, game build, resolution, and test scene in
  any graphics performance report. Do not claim acceleration based solely on
  host API availability.

## Before opening a pull request

Run `cargo fmt --all -- --check`, `cargo test --workspace`, and the frontend
build (`cd frontend && npm run build`) when those toolchains are available.
For Tauri changes, also build or launch the Linux desktop target. Report any
missing tools and checks that could not run.

## Branches and review

Use `main` for stable work. Name a focused branch such as
`feature/runtime-status` or `fix/profile-validation`. Do not force-push shared
branches. Invite collaborators through GitHub repository **Settings →
Collaborators** after verifying their account name.
