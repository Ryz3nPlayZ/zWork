---
title: How to clean up a messy spreadsheet or CSV export
description: Fix the usual problems in exported data, from extra spaces and text-as-numbers to mixed date formats and merged cells, in Excel step by step, plus a checklist to run every time.
kind: guide
updated: 2026-12-21
answer: Work on a copy, then fix problems in this order: remove blank rows and merged cells, split combined columns with Text to Columns, trim spaces with TRIM, turn text into real numbers and dates, make names and categories consistent, and remove duplicates. Excel's Power Query does all of these as recorded steps you can rerun on next month's export. An AI assistant like zWork can do the same cleanup on the file on your computer and tell you what it changed.
---

Data exported from a bank, a shop, a CRM or an old accounting system rarely arrives ready to use. Sums come out wrong, filters miss rows, and dates sort in the wrong order. Almost all of it comes down to a short list of problems with standard fixes.

## Start with a copy

Never clean the only copy. Save the original export untouched, and work in a copy or a new sheet. When a number later looks wrong, you can check it against the source.

## The usual problems and their fixes

### 1. Blank rows, title rows and merged cells

Exports often add a report title, a blank row, then headers. Delete everything above the header row. Unmerge merged cells (**Home > Merge & Center > Unmerge Cells**), then fill the gaps: select the column, **Home > Find & Select > Go To Special > Blanks**, type `=` and the up arrow, then press **Ctrl+Enter**.

### 2. Several values in one column

"Smith, Jane" or "2026-12-01 14:03" in one cell. Select the column and use **Data > Text to Columns**, choose the delimiter (comma, space) and finish. In Excel for Microsoft 365, `=TEXTSPLIT(A2, ", ")` does the same with a formula.

### 3. Extra spaces and invisible characters

Values that look equal but don't match. In a helper column use:

```
=TRIM(CLEAN(A2))
```

`CLEAN` removes non-printing characters, `TRIM` removes extra spaces. Some exports use a non-breaking space that `TRIM` misses; add `SUBSTITUTE(A2, CHAR(160), " ")` inside it.

### 4. Numbers stored as text

Left-aligned numbers with a green triangle won't add up. Select the column, click the warning icon and choose **Convert to Number**, or use **Data > Text to Columns > Finish**. Currency symbols and thousands separators in the text need removing first with Find & Replace.

### 5. Dates that aren't dates

Dates that sort alphabetically, or where 03/04 is sometimes March and sometimes April. Use **Data > Text to Columns**, step 3, and set the column format to **Date** with the order the file uses (DMY or MDY). Check a date where the day is above 12; that tells you which order is right.

### 6. Inconsistent names and categories

"NY", "New York", "new york". Make a short mapping table (what it says, what it should say) and use `XLOOKUP` to replace, or use Find & Replace for a few. Use **Data > Data Validation** with a list on the cleaned column, so new entries stay consistent.

### 7. Duplicates

Last, once values are consistent, so near-duplicates become exact ones. See [how to remove duplicates in Excel](/guides/remove-duplicates-excel).

## Make it repeatable with Power Query

If the same export arrives every week, record the cleanup once: **Data > From Table/Range** (or From Text/CSV), then use Power Query's buttons for each fix: Remove Top Rows, Split Column, Format > Trim, Change Type, Replace Values, Remove Duplicates. Each step is saved. Next week, point the query at the new file and click **Refresh**.

## Or hand the cleanup to an AI assistant

Writing the rules is most of the work, and an AI assistant can work them out from the file itself. With [zWork](/):

> Clean up export_december.csv in Downloads. Remove the title rows, split "Customer" into first and last name, convert Amount to numbers and Date to real dates (the file uses day/month/year), standardize the State column to two-letter codes, and remove exact duplicates. Save it as a new Excel file and list every change you made, with row counts.

zWork works on the file where it is, saves a new `.xlsx` next to it rather than overwriting the export, and the list of changes tells you what to spot-check.

## Checklist before you use the data

- Row count matches the original, minus the duplicates and junk rows you meant to remove.
- Every number column sums without errors, and the total matches the source system's total.
- Dates sort from oldest to newest correctly; nothing in the year 1900 or the future.
- Filter each category column: no near-identical values left.

## FAQ

### What's the quickest single fix?

`TRIM` on the key columns. Stray spaces cause more failed lookups and false duplicates than anything else.

### Is it safe to give a messy export to an AI?

The data goes to whichever AI model does the work. With zWork the file stays on your computer and only the text needed for each step goes to the model you chose; with a [local model](/guides/use-a-local-ai-model-on-your-files) nothing goes out at all.
