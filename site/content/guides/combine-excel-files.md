---
title: How to combine multiple Excel files into one sheet
description: Merge a folder of Excel or CSV files into one table with Power Query, copy and paste, or an AI assistant, and how to handle files whose columns don't match.
kind: guide
updated: 2026-12-21
answer: In Excel, use Data > Get Data > From File > From Folder, pick the folder and click Combine. Power Query stacks every file into one table and adds the file name to each row, and next month you only click Refresh. It works when the files share the same columns. When the columns are named or ordered differently, rename them in Power Query first, or ask an AI assistant like zWork to read the folder, line up the columns and save one .xlsx.
---

Monthly exports, one file per branch, a spreadsheet from each person on the team: sooner or later someone needs them in one table. Copying sheet after sheet works for three files and goes wrong at thirty. Here is the reliable way, and what to do when the files don't quite match.

## Before you start

Put every file you want to combine in one folder, and nothing else. Then open two or three of them and check:

- **Same columns?** Same names, in any order, is fine for Power Query. Different names for the same thing ("Amount" in one, "Total" in another) need fixing.
- **Same sheet name or table?** Power Query combines the same sheet, or the same named table, from each file.
- **Header row on row 1?** Files with a title or blank rows above the headers need one extra step (below).

## Option 1: Power Query From Folder (best for most people)

1. In a new workbook, go to **Data > Get Data > From File > From Folder**.
2. Pick the folder and click **Open**. Excel lists the files.
3. Click **Combine > Combine & Transform Data**.
4. Choose the sheet or table to use from each file (Excel shows the first file as the example) and click **OK**.
5. Power Query opens with every file stacked into one table and a `Source.Name` column holding the file name. Check the column types (dates, numbers), then **Home > Close & Load**.

Next month, drop the new files into the same folder and click **Data > Refresh All**. Nothing else to redo.

**If the files have rows above the headers:** in Power Query, open the **Transform Sample File** query on the left, use **Home > Remove Rows > Remove Top Rows**, then **Use First Row as Headers**. Every file gets the same treatment.

**If CSV files come out in one column:** the delimiter was guessed wrong. In the combine dialog, set the delimiter (comma, semicolon or tab) before clicking OK.

## Option 2: copy and paste, done safely

For a handful of files that you'll combine once:

1. Make a master sheet with the headers you want.
2. In each file, select the data without its header row and paste it below the last row of the master.
3. Add a column `Source` and fill it with the file name for each block, so any row can be traced.
4. Press **Ctrl+T** to turn the result into a table, then sort or filter to check for blanks and duplicates.

Check the row count at the end: it should equal the rows in every file added together.

## Option 3: an AI assistant for files that don't match

Real folders are messier than Power Query likes: one branch uses "Date", another "Order date"; one file has an extra notes column; a few are .xls from an old system. An AI assistant can read each file, map the columns to one layout and tell you what it couldn't place.

With [zWork](/), which runs on your computer, you point at the folder:

> Combine every Excel and CSV file in the "Branch sales 2026" folder into one sheet. Use these columns: Date, Branch, Product, Quantity, Amount. Match similar column names, add the file name to each row, and list any file or column you couldn't map. Save it as "All branches 2026.xlsx" in the same folder.

zWork opens the files where they are, so there's no upload or file limit, writes a real `.xlsx`, and shows each step. If the folder fills up again every month, ask it to [run the job on a schedule](/guides/schedule-recurring-ai-tasks).

## Check the combined sheet

- **Row count:** total rows equal the sum of rows in all files.
- **Blanks:** filter each important column for blanks; a blank column usually means a header didn't match.
- **Totals:** add up one number column and compare with two or three files checked by hand.
- **Duplicates:** if a file was exported twice, you'll see it here. See [how to remove duplicates in Excel](/guides/remove-duplicates-excel).

## FAQ

### Can I combine sheets from one workbook instead of separate files?

Yes. In Power Query use **Data > Get Data > From File > From Workbook**, select the workbook, and in the Navigator tick **Select multiple items** to load each sheet, then **Home > Append Queries**.

### Does From Folder work on a Mac?

Recent versions of Excel for Mac include Power Query with folder import. If your version doesn't show **From Folder**, update Excel or use the copy and paste method.

### Will the combined sheet update by itself?

Not by itself. Power Query updates when you click Refresh. A scheduled AI job can do the whole thing on a set day without you opening Excel.
