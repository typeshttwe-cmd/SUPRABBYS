# GitHub setup

The intended remote is a **private** repository named `suprabbys`, with `main`
as the stable branch. Do not commit GitHub tokens, personal access tokens,
cookies, `.env` files, or private signing keys.

## Initial setup (maintainer)

1. Install Git and GitHub CLI (`gh`).
2. Authenticate with `gh auth login`; check with `gh auth status`.
3. Configure `git config --global user.name` and `git config --global
   user.email` to the intended commit identity.
4. From the project root, initialize only if `.git` is absent:

   ```sh
   git init -b main
   git add .
   git status --short
   git diff --cached --check
   git commit -m "Build SUPRABBYS runtime and desktop foundation"
   ```

5. Create a private repository if it does not already exist:

   ```sh
   gh repo create suprabbys --private --source=. --remote=origin
   git push -u origin main
   ```

   If the repository already exists, inspect its default branch and remote
   history before adding `origin` or pushing. Never force-push or replace
   another developer's commits.

The project now has an empty local Git repository on `main`. This environment
has Git but does not have `gh`, GitHub CLI authentication, or a configured
commit identity. No GitHub remote, commit, or push has been completed yet.

## Invite a friend

Ask for their exact GitHub username, then open the private repository and go to
**Settings → Collaborators → Add people**. Search the username, select the
correct account, and send the invitation. They must accept before gaining
access. Grant only the permission level they need.
