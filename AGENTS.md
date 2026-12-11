# SUPRABBYS coding-agent instructions

## Project rules

- Inspect existing code and repository state before changing project structure.
- Keep runtime claims limited to features that are implemented and verified.
- Do not claim NVIDIA/Android acceleration, FPS, latency, or frame pacing
  without measurements from a named host, driver, runtime/image, game build,
  and repeatable workload.
- Do not manipulate game files, bypass anti-cheat, or alter HWID verification.
- Do not use privileged commands or modify system state without explicit user
  approval. Never make installation or driver setup an implicit app action.
- Pass process arguments as arrays, not shell-interpolated user strings.
- Keep `main` stable and use feature branches for independent work. Preserve
  history; never force-push or overwrite another contributor's work.
- Do not put credentials, tokens, signing keys, private logs, or local profiles
  in the repository.
- Run formatting and tests only when relevant and available; state missing
  toolchains and unrun checks plainly.

## Exact chat message `STOP`

Treat a user message exactly equal to `STOP` as a Codex conversation workflow,
not as a SUPRABBYS CLI feature. Finish the current safe operation, start no new
development tasks, inspect Git status and changed files, scan intended changes
for accidental secrets, and run available formatting and tests. Stage intended
changes only, commit descriptively, push the current branch, and verify the
remote commit. Report failures honestly. If pushing fails, keep the local
commit. Never force-push. If the commit identity is missing, ask for the
maintainer identity before creating the commit.
