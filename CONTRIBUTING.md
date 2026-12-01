# Contributing

Thank you for helping. One person reviews every pull request, so the most useful
thing you can do is make yours quick to check. Often, that means testing someone
else's pull request instead of opening another.

**Using a coding agent?** It must follow [AGENTS.md](AGENTS.md). You're
responsible for what it posts: read the change and the description before they
go up.

## Never post

- **Anything from the game:** no files, code, shader dumps or disassembly
  ([docs/asset-policy.md](docs/asset-policy.md)). Screenshots must not be
  committed.
- **Gameplay or cutscene videos:** don't attach them to issues, pull requests
  or discussions.
- **Screenshots:** describe the problem in words and attach the log first. Add
  a screenshot only when the fault is visual and hard to describe (corruption,
  wrong colours, missing surfaces), cropped to the fault, with the time it
  happened so it can be matched to the log.
- **Where to get the game:** don't ask for or share links or sources.
- **Private information:** check logs for your Windows user name and PC name.

## Reporting a problem

1. Check [docs/troubleshooting.md](docs/troubleshooting.md), then try the latest release.
2. Search the open and closed issues. If yours is open, add your logs and
   hardware there instead of opening another.
3. Otherwise, open one issue per problem, with both logs (see the top of the
   [README](README.md)), your GPU, Windows version and release.

Issues, pull requests and questions all go to VIctory-SandBar's own repository,
`https://github.com/SandBar-developer/VIctory-SandBar`; ask questions in its Discussions.

## Sending a pull request

1. Search the open pull requests for the same problem and the same files. If one
   already covers it, **test that one and post your results there**.
2. Comment `/claim` on the issue, if there is one, or open a draft pull request
   early. A claim only tells others you're working on it; it doesn't reserve the issue.
3. Make one change per pull request, on a branch from the latest `main`.
4. Fill in the template. If it fixes an issue, write `Fixes #123`. Start the title
   with tags such as `[pr-fix][memory]`, which a bot turns into
   labels (the list is at `https://github.com/SandBar-developer/VIctory-SandBar/labels`).
5. Say what you tested and what you didn't. For speed claims, give before and
   after numbers from the same scene, settings and hardware.
6. Before opening another, update or close any of yours that conflict with `main`,
   and close any that are no longer needed.

**A green tick may come only from the label bot.** The build and tests passed only
if the `check` job of the `CI` workflow did.
