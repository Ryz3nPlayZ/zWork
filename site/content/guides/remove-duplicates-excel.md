---
title: How to find and remove duplicates in Excel
description: Highlight, count or remove duplicate rows in Excel, keep the right copy when duplicates differ, and catch near-duplicates like extra spaces or different spelling.
kind: guide
updated: 2026-12-21
answer: Select the table and use Data > Remove Duplicates, then tick the columns that define a duplicate (for example, just the email or invoice number). Make a copy first, because Excel deletes the extra rows and keeps the first one it finds. To look before deleting, use Conditional Formatting > Duplicate Values or a COUNTIF column. Near-duplicates, such as "Acme Ltd" and "ACME Ltd.", need cleaning first or a fuzzy match.
---

Duplicates sneak in when lists are merged, exports are run twice or two people enter the same customer. Removing them is one click; removing the right ones takes a little thought.

## Decide what counts as a duplicate

Before you touch anything, decide which columns make two rows "the same":

- **Every column identical:** a row exported twice.
- **Same key:** same email, invoice number or order ID, even if other columns differ. Usually this is what you mean.

And decide which copy to keep: the first, the newest, or the one with the most information.

## Look first: highlight or count duplicates

**Highlight:** select the key column, then **Home > Conditional Formatting > Highlight Cells Rules > Duplicate Values**. Every repeated value turns red.

**Count:** add a column next to the table:

```
=COUNTIF([Email], [@Email])
```

Anything above 1 is a duplicate. Filter for values greater than 1 to see every group. In Excel for Microsoft 365, `=UNIQUE()` gives a clean list without touching the original, for example `=UNIQUE(A2:A500)`.

## Remove duplicates

1. Save a copy of the file, or copy the sheet. Remove Duplicates can't be undone after you save.
2. Click inside the table and choose **Data > Remove Duplicates**.
3. Untick every column except the ones that define a duplicate. Leave **My data has headers** ticked.
4. Click **OK**. Excel says how many rows it removed and how many unique rows remain.

Excel keeps the **first** row of each group, top to bottom. To keep the newest instead, sort by date newest first before step 2.

## When duplicates differ: keep the best copy

Say a customer appears twice with the same email, but one row has a phone number and the other doesn't. Remove Duplicates would keep whichever comes first. Better:

1. Sort by email, then put the most complete rows first (for example sort by phone, blanks last).
2. Then remove duplicates on the email column.

Or, in Power Query, **Group By** the key and pick the maximum date or the non-blank value for each column.

## Near-duplicates

Exact-match tools miss these:

- Extra spaces: `"jane@acme.com "` vs `"jane@acme.com"`. Fix with `=TRIM()`.
- Case: `Jane@Acme.com`. Fix with `=LOWER()`.
- Spelling: "Acme Ltd", "ACME Ltd.", "Acme Limited". No formula fixes these reliably.

Clean the first two in a helper column, then remove duplicates on the helper column. For the third, Excel's free **Fuzzy Lookup** add-in (Windows) or Power Query's fuzzy merge can group similar names, but check every group by eye.

An AI assistant is good at the last kind, because it reads the names the way a person does. With [zWork](/):

> In customers.xlsx, find rows that are probably the same customer: same email, or company names that differ only by spelling, "Ltd", "Inc" or punctuation. Don't delete anything. Make a new sheet listing each group side by side and which row you'd keep, with the reason.

It writes the review sheet and changes nothing in the original until you say so. By default, zWork asks you to approve before it deletes rows.

## FAQ

### Why didn't Remove Duplicates find my duplicates?

Usually hidden differences: spaces, a number stored as text in one row, or different case. Clean the column with `TRIM` and `LOWER` in a helper column and try again on that.

### Can I remove duplicates across two sheets?

Combine them first (see [combining Excel files](/guides/combine-excel-files)), or use `COUNTIF` against the other sheet to flag rows that appear in both, as in [comparing two spreadsheets](/guides/compare-two-spreadsheets).

### Does Google Sheets have the same feature?

Yes: **Data > Data cleanup > Remove duplicates**, and `=UNIQUE()` works the same way.
