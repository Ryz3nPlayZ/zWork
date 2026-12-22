---
title: How to fill a Word template from Excel data (one document per row)
description: Create a separate Word document for every row of a spreadsheet, such as letters, certificates, contracts or client summaries, with Word's mail merge, and when an AI assistant is the easier route.
kind: guide
updated: 2026-12-20
answer: Use Word's mail merge. Put your data in an Excel table with one row per document and clear column headers, write the Word template, insert merge fields with Mailings > Insert Merge Field, preview, then use Finish & Merge > Edit Individual Documents. To save each row as its own file you need a macro or an add-in. When the text should change from row to row beyond swapping in fields, an AI assistant like zWork can write one finished Word file per row from the same spreadsheet.
---

Turning a spreadsheet into a stack of documents comes up constantly: offer letters, certificates, renewal notices, one-page client summaries. Word has done this for decades with mail merge. It's worth knowing how to use it well, and where it stops.

## Prepare the spreadsheet

- One row per document, one column per piece of information.
- Short, plain headers with no spaces or symbols: `FirstName`, `Company`, `RenewalDate`, `Amount`. Word shows these names when you insert fields.
- No blank rows, merged cells or totals in the data range.
- Format dates and money in Excel the way you want them printed. Mail merge can lose formatting; see the tips below.

## Mail merge step by step (Word for Windows or Mac)

1. Open your template in Word, or write the document with placeholders where the data goes.
2. Go to **Mailings > Start Mail Merge** and pick **Letters** (it works for any document).
3. **Mailings > Select Recipients > Use an Existing List**, choose the Excel file and the sheet.
4. Click where each value belongs and use **Insert Merge Field** to place `FirstName`, `Company` and so on.
5. Click **Preview Results** and step through a few records with the arrows.
6. **Finish & Merge > Edit Individual Documents** creates one long document with every record, separated by section breaks. Choose **Print Documents** or **Send Email Messages** (Windows, with Outlook) if that's the goal.

## Getting one file per row

Word's built-in merge produces one combined document, not a file per person. Your options:

- Split the merged document with a VBA macro that saves each section as its own file. Many free examples exist; test on a copy.
- Use a mail merge add-in that saves individual files, often as PDFs.
- Use an assistant that writes each document separately (below).

## Formatting tips

- **Dates and numbers look wrong:** press **Alt+F9** (Option+F9 on Mac) to show field codes and add a format switch, for example `{ MERGEFIELD RenewalDate \@ "d MMMM yyyy" }` or `{ MERGEFIELD Amount \# "$#,##0.00" }`, then press Alt+F9 again.
- **Optional lines:** use **Rules > If...Then...Else** to print a sentence only when a column has a value.
- **Leading zeros vanish** (postcodes, IDs): store those columns as text in Excel.

## When mail merge isn't enough

Mail merge swaps values into fixed text. It's the wrong tool when each document needs different wording: a client summary that describes what happened with that client, a cover letter that depends on the role, a report paragraph that changes with the numbers.

That's where an AI assistant can take the template and the spreadsheet and write each document properly. With [zWork](/), which works on the files on your computer:

> Use "Renewal letter.docx" in my Templates folder as the layout and clients.xlsx as the data. Write one Word letter per row, saved as "Renewal - [Company].docx" in a new folder. Keep the template's wording, but change the second paragraph to mention what each client used most, from the Usage column. Show me the first two before doing the rest.

zWork writes real `.docx` files, one per row, into the folder you name, and shows each step. Asking to see the first couple before it does the rest is a good habit for any batch job. When the same documents are needed every month, ask zWork to [keep the job and run it on a schedule](/guides/schedule-recurring-ai-tasks).

## FAQ

### Can I do mail merge with Google Docs and Sheets?

Gmail has a mail merge for emails on some Google Workspace plans. For one Google Doc per row there's no built-in option; use an add-on, or export to Word and Excel.

### How do I merge into a PDF for each person?

Merge to individual Word files first (with a macro, add-in or assistant), then save each as PDF. Some add-ins and assistants can produce PDFs directly.

### Why does my merge show the wrong decimal places?

Word reads the underlying value, not Excel's formatting. Add a numeric picture switch to the field, as shown above.
