# Instructions for AI agents

## Commits

- Commit with `git commit -s`, so that every commit has a `Signed-off-by` line of the human author
- Do not add any AI attribution (Claude, Codex, Devin, Cursor, etc) to commit messages and pull requests:
  no `Co-Authored-By` trailers, no "Generated with ..." lines, no agent as the author or committer

## Pages

- Read [design/ui-styles.md](design/ui-styles.md) before you add or change anything in `static/js/pt_new.js` or `static/css/pt_new.css`:
  the colors, the ready classes, the badges, and how popups (tooltips) are made
- The guide for newcomers is `tutorial/README.md`, for GitHub and for the page of the button `?`. The comment at its top
  tells how it works. When you change what it explains (checks, expectations, profiles,
  the page of a job, the tools of MCP), change it too, in very simple English
- `README.md` is only about the server: its installation, settings and development. The ideas and the pages are in the guide. The fields of
  the uploads, the talk with a running suite and the exact rules of the verdicts are in `docs/suite-api.md`. Do not repeat one in another
