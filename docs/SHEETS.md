# Spreadsheets

Zenocast reads local spreadsheets so producers can run scores, names and titles from Excel or
a CSV file and see them update on air.

## Spreadsheet feed (Control Room)

Control Room → **Spreadsheet feed** → *Link spreadsheet…* and pick a `.xlsx`, `.xlsm`, `.csv`
or `.tsv` file laid out as key / value pairs:

| A (key) | B (value) |
| :--- | :--- |
| `key` | `value` |
| `match.team1.name` | `Sentinels` |
| `match.team1.score` | `13` |
| `match.title` | `Grand Final` |

- The first row is skipped when its second cell reads `value`.
- Keys may not contain spaces; whole numbers become numbers, everything else text.
- The file is checked every 0.75 s and re-read when it is saved; values go straight into the
  live data store, so text sources using `{match.team1.score}` update on air.
- If the file is missing or unreadable the feed shows the error and keeps the last values.
- The linked path is saved with the project.

## Library: cell and range bindings

`zeno-data::sheet` also provides `SheetSyncEngine` with single-cell and range bindings
(`B2` → `scoreboard.team1.score`, `A2:C6` → a table for a repeater layer), Excel lock-file
handling and change detection. These bindings are not exposed in the studio UI yet.

Only local files are supported. Google Sheets and published CSV URLs are not.

## Limits

Workbook parts are capped at 128 MB decompressed and sheets at 2 million cells / 4096
columns, so a malformed or hostile file cannot exhaust memory.
