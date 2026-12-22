---
title: How to use AI to write Excel formulas, and check them
description: Get working Excel formulas from an AI assistant by describing your columns and the result you want, plus how to test a formula before you trust it and when to ask for the finished sheet instead.
kind: guide
updated: 2026-12-21
answer: Describe your data to the AI exactly: the sheet and column letters, what's in them, two or three example rows and the result you expect. Ask for one formula and an explanation of each part. Paste it into one cell, test it on rows where you know the answer, including blanks and edge cases, then fill down. When the job is bigger than one formula, an assistant like zWork can open the workbook on your computer and build the formulas in the file itself.
---

AI assistants are good at Excel formulas: they know `XLOOKUP`, `SUMIFS`, `FILTER` and the rest better than most people. The trouble is that they don't see your sheet. Give them a vague question and you get a formula that's correct for a sheet you don't have.

## Describe your sheet properly

Include:

- **Where the data is:** sheet name, column letters, header row, where the data starts.
- **What each column holds,** with the format: "B is the order date (real dates), D is the amount in dollars, E is the region as text".
- **Two or three example rows.**
- **The result you want,** for a specific example: "for row 5 the answer should be 1,250".
- **Your Excel version,** if it's older than Microsoft 365, because newer functions like `XLOOKUP`, `FILTER` and `LET` won't exist.

A good request:

> In Excel 365, sheet Orders has headers in row 1. A is Order ID, B is Date, C is Customer, D is Region (North, South, East, West), E is Amount. In sheet Summary, cell B2 holds a region and B3 a month as a date (first of the month). I want B5 to be the total Amount for that region in that month. Give me one formula and explain each part.

## Common formula requests that work well

- **Look up a value from another sheet:** `XLOOKUP` (or `INDEX`/`MATCH` in older Excel).
- **Total with conditions:** `SUMIFS`, `COUNTIFS`, `AVERAGEIFS`.
- **Pull matching rows:** `FILTER`, with `SORT` around it.
- **Clean text:** `TRIM`, `PROPER`, `TEXTBEFORE`, `TEXTAFTER`, `TEXTSPLIT`.
- **Dates:** `EOMONTH` for month ends, `NETWORKDAYS` for working days, `DATEDIF` for ages and durations.
- **Flag problems:** `IF` with `ISBLANK`, `ISNUMBER`, or comparisons, for check columns.

## Test before you fill down

A formula that works on one row can still be wrong. Before trusting it:

1. **Test on rows where you know the answer,** worked out by hand.
2. **Test the edge cases:** a blank cell, a value that isn't found, a zero, text where a number should be, the first and last day of a month.
3. **Check the ranges** are absolute where they should be (`$A$2:$A$500`), so filling down doesn't shift them.
4. **Use Formulas > Evaluate Formula** to step through a complex formula and see each part's value.

If something's off, paste the formula, the input and the wrong result back to the AI and ask why.

## When one formula isn't the job

Often the real task is bigger: a summary sheet with a dozen formulas, a check column, a pivot, formatting. Copying formulas one by one from a chat into Excel gets tedious. An assistant that can open the file does it in place. With [zWork](/):

> Open Sales 2026.xlsx in my Reports folder. Add a Summary sheet with total sales per region per month using SUMIFS on the Orders sheet, a column with the change from the previous month, and conditional formatting for drops over 10%. Use formulas, not pasted values, so it updates when Orders changes.

zWork works on the workbook on your computer and writes formulas you can click into and check, rather than fixed numbers. For full reports built this way, see [a monthly sales report in Excel](/guides/monthly-sales-report-excel).

## FAQ

### Is Copilot in Excel the same thing?

Copilot is Microsoft's assistant inside Excel, and it can suggest formulas for the open workbook on supported plans. A general AI assistant works from your description, or, like zWork, by opening the file itself. See [Copilot in Excel alternatives](/guides/copilot-in-excel-alternative).

### Why does the AI's formula give #NAME?

Usually a function your Excel version doesn't have (`XLOOKUP` in Excel 2016, for example) or a misspelled function name. Also check that sheet names with spaces are in quotes: `'Order list'!A:A`. Tell the AI your version and ask for an alternative.

### Can AI write VBA macros too?

Yes, and the same rules apply: describe the sheet precisely, test on a copy, and read what the macro does before you run it on real data.
