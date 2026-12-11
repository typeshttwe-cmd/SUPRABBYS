# Git workflow

- Stable changes land on `main`; use short-lived feature branches for work in
  progress (`feature/...`, `fix/...`, `docs/...`).
- Pull the latest branch before starting. Review `git status` and `git diff`
  before staging. Stage only files related to the change.
- Run available formatters and tests. Record missing tools and failed checks.
- Commit with a concise, descriptive message. Push the current branch and
  verify the remote branch/commit. Never force-push.
- For shared work, open a pull request into `main`; do not merge unrelated or
  unreviewed changes.

## Chat-triggered `STOP` workflow

`STOP` is a conversation instruction for the coding agent, not a command that
the SUPRABBYS Rust program can intercept. When the user sends a message whose
entire content is exactly `STOP`, the agent should finish any current safe
operation, start no new development work, inspect Git status and the diff,
review changed files, scan intended changes for likely secrets, and run
available formatting/tests. It should stage only intended files, create a
descriptive local commit, push the current branch, and verify the pushed commit.

If checks fail, report that honestly. If remote authentication or connectivity
is unavailable, keep the local commit and report the exact blocker. Never
force-push. If no commit identity is configured, stop before committing and
request the maintainer's Git name/email rather than inventing one.
