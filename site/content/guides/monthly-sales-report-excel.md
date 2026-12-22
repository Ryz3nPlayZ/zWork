---
title: How to make a monthly sales report in Excel
description: Build a one-page monthly sales report from raw order data, with a pivot table, month-over-month change, top products and a chart, and update it each month in a few clicks.
kind: guide
updated: 2026-12-21
answer: Put raw orders in one Excel table with date, product, customer, quantity and amount. Insert a pivot table with months in rows and amount in values, add a second for top products, and show month-over-month change with a % Difference From calculation. Add a chart, and next month paste the new orders into the table and click Refresh All. An AI assistant like zWork can build the whole report from your export and write it to Excel or Word.
---

A good monthly sales report answers four questions on one page: how much did we sell, how does that compare with last month and last year, what sold best, and is anything going wrong. Everything below is built from one table of orders, so next month's report is a refresh, not a rebuild.

## Step 1: get the orders into one table

Export orders from your shop, POS or accounting system as CSV. Keep one row per order (or per order line) with at least:

| Date | Order ID | Customer | Product | Category | Quantity | Amount |
|---|---|---|---|---|---|---|

Clean it first if needed: real dates, numbers as numbers, no title rows. [Cleaning up a messy export](/guides/clean-up-messy-spreadsheet) covers the usual fixes. Then select it and press **Ctrl+T** to make it a table and name it `Orders` (**Table Design > Table Name**).

## Step 2: monthly totals with a pivot table

1. Click inside the table, **Insert > PivotTable > New Worksheet**.
2. Drag **Date** to Rows. Excel groups by year and month automatically; if not, right-click a date and choose **Group > Months and Years**.
3. Drag **Amount** to Values (it shows Sum of Amount). Drag **Order ID** to Values too, and set it to **Count** for the number of orders.

## Step 3: month-over-month change

Drag **Amount** into Values a second time. Click it, **Value Field Settings > Show Values As > % Difference From**, base field **Date** (months), base item **(previous)**. Each month now shows its change from the month before.

Average order value is one more column next to the pivot: amount divided by order count.

## Step 4: top products

Insert a second pivot table from the same `Orders` table: **Product** in Rows, **Amount** in Values, **Date** in Filters set to the current month. Then right-click a product, **Filter > Top 10**, and set it to the top 5 by Sum of Amount. Sort largest to smallest.

## Step 5: a chart and the page

- Select the monthly pivot, **Insert > PivotChart > Line** (or column) for the trend.
- On a separate sheet called `Report`, put the headline numbers at the top with `GETPIVOTDATA` or plain cell links: this month's sales, change from last month, orders, average order value.
- Write two or three sentences under the numbers: what moved and why. The numbers say what; the sentences say why it matters.

## Step 6: next month

Paste the new month's orders at the bottom of the `Orders` table (it grows automatically) and click **Data > Refresh All**. Every pivot and chart updates.

## Let an AI assistant build it

If the export arrives every month and the report always has the same shape, it's a good job to hand over. With [zWork](/):

> Use orders_december.csv in my Shop folder. Make a one-page monthly sales report as an Excel file with: total sales, orders and average order value compared with November and with December last year (use orders_2025.xlsx for last year), the top 5 products, sales by category, and a line chart of the last 12 months. Add three sentences on what changed. Save it in Shop/Reports.

The report comes back as an `.xlsx` whose totals are formulas pointing at the order data, so you can click any number and see where it came from. Read its three sentences against the chart before you forward the report. To have it ready on the first of each month, [put it on a schedule](/guides/schedule-recurring-ai-tasks). A weekly version for a team or client is covered in [automating a weekly status report](/guides/automate-weekly-report).

## FAQ

### Pivot table or formulas?

Pivot tables are faster to build and easier to change. Formulas such as `SUMIFS` give you more control over layout. Many reports use pivots for the working and formulas on the final page.

### How do I compare with the same month last year?

Keep all years in one Orders table. In the pivot, add Years to Columns, or use **% Difference From** with base field **Years** and base item **(previous)**.

### Does this work in Google Sheets?

Yes. **Insert > Pivot table** works the same way, and Google Sheets can group dates by month in the pivot editor.
