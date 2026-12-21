---
title: How to turn a timesheet into an invoice
description: Bill clients from your logged hours without retyping them, with an Excel invoice template, SUMIFS by client and project, or an AI assistant that builds the invoice from your timesheet.
kind: guide
updated: 2026-12-21
answer: Keep hours in one table with date, client, project, description and hours. At the end of the period, total the hours per client and project with SUMIFS or a pivot table, multiply by the rate, and copy the totals into an invoice template with your details, the client's details, an invoice number, payment terms and a due date. An AI assistant like zWork can read the timesheet, fill a Word or Excel invoice per client and save each as a file for you to check and send.
---

If you bill by the hour, the invoice is a summary of your timesheet. The common mistakes are retyping hours by hand, forgetting a project, and leaving out the details that get you paid on time. Here is a setup that avoids all three.

## Step 1: one timesheet table

Use a single table for all clients, not a sheet per client. Format it as a table (Ctrl+T) and name it `Timesheet` in **Table Design > Table Name**:

| Date | Client | Project | Description | Hours | Billable |
|---|---|---|---|---|---|

- Enter hours as decimals (1.5, not 1:30), or convert a time like 1:30 with `=A2*24` if your timer exports times.
- Keep descriptions specific ("Reviewed Q4 contract, 2 rounds of edits"). They go on the invoice and answer the client's questions before they ask.
- Mark non-billable time (internal admin, rework) in the **Billable** column instead of deleting it. It shows where your time goes.

Most time trackers (Toggl, Clockify, Harvest) export a CSV that fits this layout.

## Step 2: total hours per client

For one client and month, a formula:

```
=SUMIFS(Timesheet[Hours], Timesheet[Client], "Acme", Timesheet[Billable], "Yes", Timesheet[Date], ">="&DATE(2026,12,1), Timesheet[Date], "<"&DATE(2027,1,1))
```

For every client at once, a pivot table: **Insert > PivotTable**, put Client and Project in Rows, Hours in Values, and Date in Filters set to the month.

## Step 3: the invoice template

An invoice that gets paid quickly has:

- your name or business name, address and contact email;
- the client's name and billing address (and their PO number, if they use one);
- a unique **invoice number** and the **invoice date**;
- line items: project or description, hours, rate, amount;
- subtotal, tax if you charge it, and total;
- **payment terms and due date** ("Due within 14 days, by January 14, 2027");
- how to pay.

Excel and Word both have free invoice templates (**File > New**, search "invoice"). Keep one master copy and save each invoice as a new file named like `2026-012 Acme.pdf`.

## Step 4: fill it without retyping

**By hand:** copy each client's pivot rows into the line items. Fine for two or three clients.

**With Word mail merge:** if every invoice has the same number of lines, see [filling a Word template from Excel](/guides/fill-word-template-from-excel).

**With an AI assistant:** variable line items per client is where mail merge struggles and an assistant doesn't. With [zWork](/):

> Read December from timesheet.xlsx in my Business folder. For each client with billable hours, make an invoice from Invoice template.docx: one line per project with hours, my rate of $85, and the amount; numbered from 2026-012; dated today; due in 14 days. Save each as Word and PDF in Invoices/2026-12, and give me a table of clients and totals.

You end up with one Word and one PDF invoice per client in the month's folder. Read the table it gives you against your pivot totals before sending anything. When you ask it to email the invoices, it drafts them and waits for your OK.

## After you send

Keep a list of sent invoices with number, client, amount, due date and paid date. When one passes its due date, [chasing unpaid invoices](/guides/chase-unpaid-invoices) has reminder templates for each stage.

## FAQ

### Should I show hours or a fixed amount?

Showing hours, rate and description is standard for hourly work and leads to fewer questions. For fixed-price work, show the deliverable and the price, and keep your hours for yourself.

### How do I number invoices?

Any scheme works as long as numbers are unique and in order. A year prefix (2026-001, 2026-002) is easy to read and to sort.

### Can this run every month on its own?

Yes, as a [scheduled job](/guides/schedule-recurring-ai-tasks) on the first working day of the month. Keep the sending step for yourself.
