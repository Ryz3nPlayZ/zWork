---
title: How to turn a pile of receipts into a spreadsheet
description: Get paper and email receipts into one expense sheet with date, merchant, amount, tax and category, using your phone, Excel or an AI assistant, and keep them ready for tax time.
kind: guide
updated: 2026-12-21
answer: Photograph paper receipts and save them, with emailed receipts as PDFs, into one folder per month. Then either type each one into a sheet with columns for date, merchant, amount, tax, category and file name, or let an AI assistant read the folder and fill the sheet for you. zWork reads photos and PDFs from a folder on your computer and writes one row per receipt to an .xlsx. Check the totals against your card statement before you file.
---

Receipts arrive as crumpled paper, email attachments, and PDFs in a downloads folder. At the end of the month, or the year, someone has to turn them into a list an accountant can use. The work splits into two parts: collecting the receipts in one place, and getting the numbers out.

## Step 1: collect everything in one folder

Make a folder per month, for example `Receipts/2026-12`.

- **Paper receipts:** photograph them the day you get them, flat and in good light. On iPhone, the Notes app's document scanner or the Files app's **Scan Documents** makes a clean PDF; on Android, Google Drive's scan button does the same. Save into the month's folder.
- **Emailed receipts:** save the PDF attachment, or print the email to PDF.
- **Name files simply:** `2026-12-03 Staples.pdf` makes a folder easy to scan by eye later.

Thermal paper receipts can fade within months, so the photo is the record that lasts. Check what your tax authority accepts as a copy.

## Step 2: set up the sheet

Use these columns:

| Date | Merchant | Description | Net | Tax | Total | Currency | Payment | Category | File |
|---|---|---|---|---|---|---|---|---|---|

- **Category** should use your accountant's list (meals, travel, office supplies, software) so nothing needs recoding later. Add it as a Data Validation dropdown.
- **File** holds the receipt's file name so every row can be traced to its proof.
- Format as a table with **Ctrl+T** so totals and filters work.

## Step 3: get the numbers in

**By hand:** fine for a few dozen receipts a month. Open each image, type the row, move on.

**With an AI assistant:** modern AI models read receipt photos well, including crooked and faded ones. With [zWork](/), which runs on your computer:

> Read every receipt in Receipts/2026-12 (photos and PDFs). Add one row per receipt to Expenses 2026.xlsx with date, merchant, net, tax, total, currency and the file name. Pick a category from this list: Meals, Travel, Office, Software, Other. Mark any receipt you couldn't read clearly instead of guessing.

The rows land in your own Expenses workbook, each with the receipt's file name, so you can open the photo behind any line. That last sentence in the prompt matters: a blank marked for review is better than a confident wrong amount.

## Step 4: check against your statement

Receipts and card charges should match. Export the month's card or bank statement and compare totals, or match line by line with the method in [comparing two spreadsheets](/guides/compare-two-spreadsheets). Charges with no receipt are the ones to chase now, not in April. If your bank export is the starting point instead, see [turning a bank statement into an expense report](/guides/bank-statement-to-expense-report).

## Make it a monthly habit

The work is easy when it's small. A recurring job on the first of each month (read last month's folder, add the rows, list what's missing) keeps it small. In zWork, ask it to [run the job on a schedule](/guides/schedule-recurring-ai-tasks).

## FAQ

### Do I need a receipt scanning app?

Not necessarily. Apps like Expensify or Dext are worth it if your company already uses them or you need approvals. For a freelancer or a small office, a folder of photos plus a spreadsheet is enough, and the sheet is yours.

### How long should I keep receipts?

It depends on the country and the type of expense. In the US the IRS generally says to keep records for at least three years, longer in some cases. Ask your accountant for your situation.

### What about receipts in other currencies?

Keep the original amount and currency in the sheet, and add a converted column using the rate on the transaction date, or the amount your card statement actually charged.
