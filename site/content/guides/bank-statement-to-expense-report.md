---
title: How to turn a bank statement into an expense report in Excel
description: Turn a bank or credit card CSV export into a categorized expense report in Excel, step by step with formulas and a pivot table, or have an AI assistant do it every month.
kind: guide
updated: 2026-12-20
answer: Download the statement as a CSV, open it in Excel, keep the date, description and amount columns, add a Category column filled from a small lookup table of keywords, then summarize with a pivot table by category and month. Once the lookup table exists, next month takes a few minutes. An AI assistant like zWork can do the whole thing from the export and hand back a finished .xlsx.
---

Most banks and card providers let you export transactions as a CSV file. That file is the raw material for an expense report: one row per transaction, with a date, a description and an amount. The work is cleaning it, sorting each line into a category and adding it up.

## What you need

- A CSV or Excel export from your bank or card for the period (look for **Download**, **Export** or **Statements** in online banking, and pick CSV rather than PDF).
- Excel, or any spreadsheet that has `XLOOKUP` or `VLOOKUP` and pivot tables.
- A list of the categories you report on: travel, meals, software, office supplies and so on.

If your bank only gives you PDF statements, see [how to get data from PDFs into Excel](/guides/pdf-invoices-to-excel) first.

## Step by step in Excel

1. **Open the CSV and turn it into a table.** Click any cell, press **Ctrl+T** (**Cmd+T** on Mac) and tick "My table has headers". Tables keep formulas and formatting consistent as rows change.
2. **Delete what you don't report.** Remove columns like running balance or reference numbers. Filter out transfers between your own accounts and card repayments, or they will count twice.
3. **Make amounts one sign.** Many exports show spending as negative numbers. Add a column `Spent` with `=-[@Amount]` (or `=ABS([@Amount])` if the file mixes signs and you have already removed refunds and income).
4. **Build a keyword lookup.** On a new sheet, make a two-column table named `Rules`: a keyword that appears in the bank description (`UBER`, `AMZN`, `ADOBE`) and the category it belongs to.
5. **Fill the category.** In the transactions table add a `Category` column with:

   ```
   =IFERROR(INDEX(Rules[Category], MATCH(TRUE, ISNUMBER(SEARCH(Rules[Keyword], [@Description])), 0)), "Uncategorized")
   ```

   This finds the first keyword that appears anywhere in the description. In older Excel versions you may need to confirm it with Ctrl+Shift+Enter.
6. **Fix the leftovers.** Filter `Category` to "Uncategorized", read each line and either type a category or add a new keyword to `Rules` so it is caught next time.
7. **Summarize.** Insert a pivot table: `Category` in rows, `Spent` in values, and the date grouped by month in columns if the report covers more than one month.
8. **Lay out the report.** Copy the pivot to a clean sheet with a title, the period, the total, and the list of transactions underneath for anyone who wants to check a number.

The first month is the slow one, because you are writing the rules. After that, most lines categorize themselves.

## Common problems

- **Dates come in as text.** Select the column, choose **Data > Text to Columns**, and set the column type to Date in the order your bank uses (DMY or MDY).
- **The same purchase appears twice.** Pending and posted versions of a card transaction can both appear in some exports. Sort by amount and date and remove pending lines.
- **Refunds.** Keep them as negative spending in the same category so the totals are net.
- **Several cards or accounts.** Paste the exports under each other in one table and add a `Source` column, so you can filter by card later.

## Doing it with zWork

[zWork](/) is an AI assistant that runs on your computer and works on the files already there. Point it at the export and describe the report you want:

> Turn the bank export in my Downloads folder into this month's expense report. Use the categories travel, meals, software, office and other. Leave transfers between my accounts out. Save it as an Excel file with a summary by category on the first sheet and every transaction on the second.

zWork reads the CSV, cleans it, sorts each transaction into a category, and writes a real `.xlsx` file you can open in Excel. Ask it to list the transactions it couldn't place, and you check those few instead of all of them. Every step it takes is shown as it happens.

Because this report comes back every month, you can ask zWork to keep the job and [run it on a schedule](/guides/schedule-recurring-ai-tasks): for example on the first of each month, reading the newest export in a folder. It asks before it sends anything to anyone.

Your files are opened on your computer. The text of the transactions goes to the AI model doing the work, either zWork's hosted models or [your own AI key](/guides/bring-your-own-ai-key), so pick the option you are comfortable with for financial data.

## FAQ

### Can I just paste my bank statement into ChatGPT?

You can paste a short statement and get a summary back, but you usually get a table in the chat rather than a spreadsheet, and long exports hit length limits. For a report you file every month, an assistant that writes the Excel file directly and keeps the job saves the copy and paste.

### Should I use PDF or CSV statements?

CSV whenever your bank offers it. Every number arrives as data instead of text that has to be read off a page.

### Is this the same as bookkeeping software?

No. Bookkeeping software connects to your bank and keeps a ledger. This is for the people who still have to produce a spreadsheet from an export: a monthly expense report, a reimbursement claim, or a summary for an accountant.
