# Styles of the pages

For everybody who changes the pages, people and AI agents. The pages are drawn by `static/js/pt_new.js`, the styles are in
`static/css/pt_new.css`, and the top menu is in `static/css/pt_new_nav.css`. There is no framework and no build step.

**First look for a class or a function that already does it.** Add a new one only if there is none.

## Popups (tooltips)

Never use the `title` attribute to explain something. The browser shows it after a second, it can't be styled, and it does not
work with the keyboard. Use `hint()`:

```js
`<span class="v w"${hint('Expected: at most 100 ms.\nOut of the range: 120 ms at 2,000 events')}>1 point out of the range</span>`
`<th${hint('Almost no requests fail', 'Errors')}>Errors</th>`
```

- `hint(text, title, k)` returns the whole attribute `data-tt` with the space before it, so there is no space before `${hint(`.
- The texts are plain: `hint()` escapes them. Do not call `esc()` before it. A new line is a new paragraph.
- `title` is optional. `k` is the letter of an answer, see the badges below: it puts the badge at the right of the title.
- `hintPoint()` shows it at once, on mouse over and on keyboard focus, in the box `#tp`. Do not add your own box, listener or delay.
- Do not put a `title` on the same element, its parents or its children: the browser would show a second popup.
- An element that shows only an icon or a letter also needs an `aria-label`.
- Write one to three short sentences: what it means, what was expected, and what a click does.
- The mouse can't enter a popup. Put links, buttons and long texts on the page, not in a popup.

There are three other popups, for special content. Extend them, do not copy them:

| Popup | What for |
|---|---|
| `point()`, `#tip`, dark | The values of a point of a chart, it follows the mouse |
| `jobTip()`, `#tip.jt`, dark | A job in the closed panel of a comparison |
| `envPoint()` and `kindPoint()`, `#tp`, white | The load of a container, and the icon of a chart |

`title` is still fine for the name of a button with an icon only, and for the full text of a cell that is cut with an ellipsis. Old code
has more of them: change them to `hint()` when you work on that place.

In the tests: `p.hint(selector)` returns the text of a popup, and `await p.hover(selector)` shows it and returns the box.

## Source code

`codeLines(text, language)` makes a list of lines in HTML with colors, for Python, JavaScript, Rust, Go, shell, YAML and JSON. The window
with the files of a suite is `openCode()`: it takes 90% of the screen, the files are at the left. Use both for any code, do not add a library.

## Colors

Use the variables from the top of `pt_new.css`, and no new colors.

| Variable | Use |
|---|---|
| `--bg`, `--pn` | The page, and the panels on it |
| `--ink`, `--mu` | The text, and the text that is less important |
| `--ln`, `--lk` | Thin lines, and the borders of controls and popups |
| `--ac`, `--sel` | Links and the selection, and the background of what is selected |
| `--wo`, `--be`, `--no` | Worse, better, attention |
| `--j1` to `--j6` | The compared jobs, always in the same order |
| `--c1` to `--c6` | The lines of a chart of one job |

A color is never the only sign: add a word or an icon (`✓`, `✕`, `!`, `?`).

## Ready classes

| Class | What it is |
|---|---|
| `.pn`, `.pn.pd`, `.pn.tw` | A panel, with padding, with a table that can scroll to the side |
| `.bar`, `.sp` | A row of controls, and the part of it at the right |
| `.b`, `.b.sml`, `.b.pri`, `.b.dng` | A button: usual, small, the main one, a dangerous one. Make it with `btn()` |
| `.b.sml.icb` | A button with an icon only, for a row of usual buttons. It needs `hint()` and an `aria-label` |
| `.lnk`, `.ic`, `.nm` | A button that looks like a link, an icon button, the name in a row |
| `.mu`, `.sm`, `.nw` | Less important, small, without line breaks |
| `.c-w`, `.c-g`, `.c-n` | The text is worse, better, needs attention |
| `.hide0`, `.hide1`, `.hide2` | The columns that a narrow page does not show |

Sizes come from variables too: `--cr` and `--cp` are the corners and the padding of cards, `--ch` is the height of buttons and fields,
`--r` is the corner of a control.

## Menus

Every command in a menu has an icon on the left: `mIcon(name)`, the icons are in `MENU`. They have one color, the one of the text, so a
dangerous command has a red one. Add the icon of a new command there, 16 by 16 with lines and no fill.

## Badges

- `.v` is a badge with words: `.v.w` is a problem, `.v.g` is fine, `.v.n` needs attention, `.v` alone is neutral.
- `.va` is the answer of a check. Make it with `vbadge()` or `vchip()`, a strip of letters with `vdots()`, and the history of the runs with
  `vhist()`. Their popups are already inside.

| Letter | Badge | Color |
|---|---|---|
| `p` | `✓` | `--be` |
| `d` | `✕ fail` | `--wo` |
| `n` | `! warning` | yellow |
| `u`, `m` | `? unsure`, `–` in the strips if not measured | yellow, or no color |
| `e` | `–` | no color |
| `o` | `☐ Problem` | dark red with a light text: a person has confirmed it, and it is not fixed yet. The icon is an empty checkbox, `.cb` |
| `c` | `☑ Problem` | gray with a small green checkbox, `.cb.ok`: confirmed and fixed |
| `i` | `⊘ Ignored` | gray, only a border: it counts as OK |

The first ones are what PerfTracker has found, `answers` in the summary of a job. `o`, `c` and `i` are what a person has said, see `CONFIRMED`. A page shows one badge:
`shown` of a row, or `shownOf()` of an expectation. `pbadge()` is the badge of a problem in a list, and `.va.a-r` is `↻ Needs rerun`. A new badge also goes to
the legend below the table, `legendOf()`.

## Rules

- Put every text of a user or a test through `esc()`, except in `hint()`. Numbers go through `num()` and `plural()`.
- The width of the page is not the width of the window: use `@container rt (max-width: ...)` and not `@media`.
- A row of a table has two lines at most in long lists.
- The texts are in simple English: short sentences, no jargon, no exclamation marks.
- Everything that can be clicked is a `button` or an `a`, and works with the keyboard.
- An animation takes 0.2 seconds or less.

## Before you finish

- Run the tests of the pages: `cd tests/ui && npm ci && npm test`.
- Look at the page in a browser, also when it is narrow, and check that its console has no errors.
