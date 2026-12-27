# Translating wexplorer

wexplorer shows its text in eight languages. Arabic also mirrors the
whole layout.

| Code | Language | State |
|---|---|---|
| `en` | English | source |
| `ar` | العربية (Arabic) | machine draft, awaiting review |
| `es` | Español | machine draft, awaiting review |
| `fr` | Français | machine draft, awaiting review |
| `de` | Deutsch | machine draft, awaiting review |
| `zh-Hans` | 简体中文 | machine draft, awaiting review |
| `ja` | 日本語 | machine draft, awaiting review |
| `pt` | Português (Brasil) | machine draft, awaiting review |

Every non-English table was drafted by machine. A native speaker's review
is the most useful contribution there is.

## Which language is shown

1. If `WEX_LANG` is set (to a code above, or `qps-ploc`), that language
   wins. This is meant for tests.
2. Otherwise **Settings › Shell › Language** picks one. Its default,
   *Windows' language*, follows Windows' display languages in order of
   preference, and falls back to English. The shell switches live when
   you change it. Task Manager, Media and Downloads pick it up the next
   time they start. The setup dialog always follows Windows' display
   language.

Dates, times and numbers follow Windows' **regional format**, not the
display language. A French interface on a machine set to the US region
shows US dates.

## Fixing a string on your own machine

You don't need to rebuild anything. Create
`%APPDATA%\wexplorer\translations.toml` with one table per language code:

```toml
[fr]
"Settings" = "Réglages"
"{n} items" = "{n} éléments"

[de]
"&Open" = "Ö&ffnen"
```

The key is the exact English text. Your entries win over the built-in
ones. A mistake in the file (a bad line, or a placeholder that doesn't
match) is written to the shell's log as a warning
(`translations.toml: …`), and the rest still loads.

## Fixing a string for everyone

The built-in tables are `crates/wex-core/lang/<code>.toml`. Each one is a
flat list of `"English" = "Translation"` lines, sorted by key. Edit the
line and open a pull request. CI checks every table:

- **Complete:** every string the code marks has a line.
- **Not stale:** no line for a string that is no longer used.
- **Same placeholders:** `{name}`, `{n}` and the rest appear exactly as
  in the English, though they may move around.

To check before you push:

```sh
cargo test -p wex-core every_language_is_complete
```

To list what a table is missing, one file per language:

```sh
I18N_DUMP=/tmp/missing cargo test -q -p wex-core dump_missing -- --ignored
```

## The rules

- **Placeholders** such as `{name}`, `{n}`, `{size}` and `{time}` stay as
  they are. Put them wherever your grammar needs them.
- **Counts** use separate strings for one and for many: `"1 item"` and
  `"{n} items"`. Languages with more plural forms use the "many" string
  for everything that isn't one.
- **Access keys:** `&` comes before the letter that Alt picks in a menu.
  Latin-script and Arabic tables keep the `&` on a letter of the word
  (`"&Open" = "Ö&ffnen"`). Chinese and Japanese add the Latin letter in
  brackets at the end (`"&Open" = "打开(&O)"`). `&&` is a literal `&`.
- **Shortcut names stay as Windows writes them:** Win+R, Ctrl+C, Alt+Tab,
  Enter, Esc, F2. They aren't in the tables.
- **Names that are data** aren't translated: file and folder names, app
  names, device names and the like.
- Keep strings **short**. Menus, buttons and the taskbar have little
  room. The pseudo-language tour (below) shows where text is clipped.

## What stays English

- Log files, `--status` output, and the command-line help of
  `wexplorer-setup.exe`. Bug reports and CI read these.
- The setup step log. The setup **dialog** is translated.
- Folder names on disk (Screenshots, Pictures, Videos…). Windows owns
  those, and wexplorer shows them as Windows names them.
- Registry values, window class names and configuration keys.

## For developers: making a string translatable

- Wrap every string a person reads in `tr("…")`. If it carries values,
  use `tr_fmt("{n} of {total}", &[("n", &n), ("total", &total)])`. Never
  build sentences with `format!`: word order differs between languages.
- If a string lives in a constant table, mark it with `tx("…")`. That
  changes nothing at runtime. Call `tr(…)` where it is drawn. Code that
  compares the string (a meter name, a state) keeps comparing the
  English value and translates it only when it is drawn.
- Don't give a local variable the name `tr`: it hides the function.
- Then add the new keys to every table. The completeness test lists
  them, and the dump command above writes them out.

## The pseudo-language check

`qps-ploc` is a made-up language. Every string that went through `tr`
comes out accented, a third longer, and in brackets: `⟦Šéţţîñĝš·····⟧`.
The **Design tour** workflow runs the tour once in it, keeps every string
the shell drew, and fails if any plain English remains outside the
brackets. Names that are data, listed in `ci/pseudo-allow.txt`, are let
through. Its screenshots (`design-tour-pseudo`) show where longer text
is clipped: a missing closing bracket means the end was cut off.

To try it yourself, start wexplorer with `WEX_LANG=qps-ploc`.
