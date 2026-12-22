---
title: How to extract data from PDF invoices into Excel
description: Three ways to get invoice numbers, dates, vendors and totals out of a folder of PDF invoices and into one Excel sheet, from Power Query to an AI assistant, and how to check the result.
kind: guide
updated: 2026-12-20
answer: If the PDFs have selectable text, Excel's own Get Data > From File > From PDF (Power Query) can pull tables out of them one file at a time. For a folder of invoices from different vendors, where every layout is different, an AI assistant that reads each PDF and fills one row per invoice is faster. zWork does this on the folder on your computer and saves the result as an .xlsx. Either way, check totals against a few originals.
---

A folder of PDF invoices is a common starting point for month-end work: someone needs one spreadsheet with a row per invoice, showing who it's from, the invoice number, the dates and the amounts. Typing it by hand is slow and easy to get wrong. Here are the options, from no extra software to fully automatic.

## First, check what kind of PDF you have

Open an invoice and try to select a line of text with your mouse.

- **Text selects:** the PDF contains real text. Every method below works.
- **Nothing selects, or the whole page highlights as one block:** it's a scan or a photo. You need OCR (text recognition) first. Adobe Acrobat, the Preview app's Live Text on recent Macs, and AI assistants that read images can all do this.

## Option 1: Excel's PDF import (Power Query)

Works best for invoices with a clear table and when you have a handful of them.

1. In Excel go to **Data > Get Data > From File > From PDF** and pick the invoice.
2. The Navigator lists the tables and pages Excel found. Pick the one with the line items or totals and click **Transform Data**.
3. In Power Query, remove the rows and columns you don't need, set the types (date, number), and click **Close & Load**.
4. Repeat for the next invoice, or, if every invoice comes from the same vendor and has the same layout, use **Get Data > From Folder** and combine the files.

The PDF connector is part of Excel for Microsoft 365 on Windows; on a Mac, check whether your version lists From PDF. Power Query copes well with one consistent layout. It struggles when every vendor puts the invoice number and total in a different place, which is the usual case.

## Option 2: copy, paste and a template

For a few invoices a month, a fixed template is fine: a sheet with columns `Vendor`, `Invoice number`, `Invoice date`, `Due date`, `Net`, `Tax`, `Total`, `Currency`, `File`. Open each PDF, copy the values across, and keep the file name in the last column so anyone can trace a row back to its PDF. Use Data Validation on the date and number columns to catch typos.

## Option 3: an AI assistant that reads the PDFs

Modern AI models read invoices of any layout, including scans, and can pull the same fields out of each one. The difference between tools is whether they can see your files and whether they give you back a spreadsheet or just text in a chat.

With [zWork](/), which runs on your computer, you can point at the folder directly:

> Read every PDF invoice in the "December invoices" folder on my Desktop. Make one Excel sheet with a row per invoice: vendor, invoice number, invoice date, due date, net, tax, total, currency and the file name. Add a total row, and list any invoice where net plus tax doesn't equal the total.

zWork reads each file where it is (there's nothing to upload, and no limit on how many files are in the folder), writes a real `.xlsx`, and shows each step as it goes. The last instruction in that example is worth keeping: asking the assistant to cross-check net plus tax against the total catches most misreads.

If new invoices land in the same folder every month, ask zWork to [repeat the job on a schedule](/guides/schedule-recurring-ai-tasks) and add only the new files to the sheet.

## How to check the result

Whatever method you use, extraction mistakes are quiet: a total read as a subtotal, a date in the wrong format, a missing invoice. Before you rely on the sheet:

- **Count rows against files.** The sheet should have exactly one row per PDF.
- **Check sums.** `Net + Tax = Total` on every row. A filter on a check column (`=ABS([@Net]+[@Tax]-[@Total])>0.01`) shows the rows to look at.
- **Spot-check three originals** chosen at random, plus the largest invoice.
- **Look at the dates.** Sort by date; anything far outside the month usually means day and month were swapped.

## FAQ

### Can Excel read scanned PDF invoices?

Not by itself. Power Query needs real text in the PDF. Run OCR first, or use a tool that reads images, such as an AI assistant.

### What fields should an invoice sheet have?

At least vendor, invoice number, invoice date, due date, total and currency. Add net and tax if you reclaim tax, a purchase order number if you match invoices to orders, and the file name so every row can be traced.

### Is it safe to give invoices to an AI?

It depends where they go. Invoices contain names, addresses and amounts. With zWork the files stay on your computer and only the text needed for each step goes to the AI model, either zWork's hosted models or a provider you choose with [your own key](/guides/bring-your-own-ai-key). Read more in [using AI on your files without uploading them](/guides/ai-on-your-files-without-uploading).
