---
title: How to compare two Excel spreadsheets and find the differences
description: Find what's missing, extra or different between two Excel sheets or lists, with XLOOKUP, conditional formatting or Power Query, and how to reconcile two exports that don't line up.
kind: guide
updated: 2026-12-20
answer: Pick a column that identifies each row in both sheets, such as an invoice number or email address. Use XLOOKUP (or COUNTIF) to flag rows that exist in one sheet but not the other, then compare the remaining columns with a simple equals test and filter for FALSE. For large or messy files, Power Query's merge does the same in a repeatable way. An AI assistant like zWork can reconcile the two files and write a list of every mismatch to a new sheet.
---

Comparing two spreadsheets usually means one of three questions: which rows are in one file but not the other, which rows are in both but have different values, and do the totals agree. The trick in all three is the same: find a key that identifies a row in both files.

## Step 1: choose a key

A key is a column whose value is unique per row and appears in both files: an invoice number, an order ID, an employee number, an email address. If there's no single column, build one by joining two, for example `=[@Date]&"|"&[@Amount]` for bank lines.

Clean the key in both sheets first. Most false mismatches come from formatting:

- `=TRIM()` removes stray spaces.
- `=UPPER()` makes case match.
- Numbers stored as text (left-aligned, with a green triangle) won't match real numbers. Select the column and use **Data > Text to Columns > Finish**, or wrap the key in `VALUE()`.

## Step 2: find rows missing from either sheet

Put both lists in the same workbook, on sheets named `A` and `B`, each formatted as a table (Ctrl+T). In sheet A add a column `In B?`:

```
=IF(COUNTIF(B!A:A, [@ID])>0, "yes", "missing from B")
```

Do the same in sheet B, pointing at A. Filter each column for "missing" and you have both lists of extra rows.

## Step 3: find values that differ

For rows that exist in both, pull B's value next to A's with `XLOOKUP` and compare:

```
=XLOOKUP([@ID], B!A:A, B!D:D, "not found")
```

Then add a check column such as `=[@Amount]=[@[Amount in B]]` and filter for FALSE. For money, compare with a tolerance instead, because of rounding: `=ABS([@Amount]-[@[Amount in B]])<0.01`.

If your Excel doesn't have `XLOOKUP`, use `INDEX` and `MATCH` instead: `=INDEX(B!D:D, MATCH([@ID], B!A:A, 0))`.

## Quick visual check: conditional formatting

When two sheets have the same rows in the same order (two versions of one report, say), select the range on the first sheet, choose **Home > Conditional Formatting > New Rule > Use a formula**, and enter `=A2<>B!A2`. Every changed cell lights up. This only works if no rows were added or removed in between.

## Repeatable: Power Query merge

For large files, or a comparison you redo every week, Power Query is sturdier than formulas:

1. Load both tables with **Data > From Table/Range**.
2. **Home > Merge Queries**, pick the key column in each, and choose **Full Outer** as the join kind.
3. Expand the second table's columns. Rows with blanks on one side are missing from that file; add a custom column comparing the value columns to find differences.
4. **Close & Load**. Next week, replace the source data and click **Refresh**.

Office includes an app called Spreadsheet Compare with some Microsoft 365 Apps for enterprise plans on Windows. It compares two workbooks cell by cell, including formulas, which suits checking two versions of the same file rather than reconciling two different exports.

## Reconciling two exports that don't line up

Real reconciliations are messier: a bank export against a ledger, a supplier statement against your purchase records. Dates differ by a day or two, descriptions are worded differently, one side has one payment where the other has two. Formulas get you most of the way; the rest needs judgment.

This is where an AI assistant helps. With [zWork](/), running on your computer, you can hand it both files:

> Compare supplier_statement.xlsx with our purchases.xlsx in the Accounts folder. Match invoices by invoice number, or by amount and a date within three days when the number is missing. Write a new Excel file with three sheets: matched, only on the statement, only in our records. Flag matches where the amounts differ.

zWork reads both files where they are, writes the result as a real `.xlsx`, and shows every step. Check the "differ" and "only in" sheets yourself before acting on them; that's where the real discrepancies, and any wrong guesses, are. If you reconcile the same two sources every week, ask it to [keep the job and run it on a schedule](/guides/schedule-recurring-ai-tasks).

## FAQ

### What's the fastest way to compare two columns in Excel?

Select both columns, choose **Home > Conditional Formatting > Highlight Cells Rules > Duplicate Values**, and switch the dropdown to **Unique**. Values that appear only once across both columns are highlighted. A value repeated inside one column but missing from the other isn't marked, so use COUNTIF (step 2) when that matters.

### How do I compare two sheets with different row orders?

Don't compare row by row. Use a key column with `XLOOKUP` or `COUNTIF` as in steps 2 and 3, which works regardless of order.

### Can Google Sheets do this?

Yes. `COUNTIF`, `XLOOKUP` and conditional formatting work the same way in Google Sheets.
