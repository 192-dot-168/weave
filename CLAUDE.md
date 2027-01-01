# Notes for agents

## Git is yours

Agents own git in this repo. The user doesn't care what the graph looks like, only that anything can be recovered at any time.

- Commit, branch and merge locally as you see fit, without asking. Commit often.
- **Never lose work.** Commit files before you delete, move or overwrite them, including untracked ones.
- Don't destroy history: no force-pushes, no deleting unmerged branches, no `git gc --prune=now`, no `reset --hard` or `clean` over uncommitted work.
- Say in the commit message what was removed, so it can be found again.
- Push without asking, so there is always a copy off this machine. `origin` (GitHub, public) is the backup, so never commit secrets or private data.
