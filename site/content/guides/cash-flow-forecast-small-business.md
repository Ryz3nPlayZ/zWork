---
title: How to make a simple cash flow forecast for a small business
description: Build a 13-week cash flow forecast in Excel from your bank balance, unpaid invoices and regular bills, see the week money gets tight, and keep it current in minutes a week.
kind: guide
updated: 2026-12-21
answer: Start with today's bank balance. In a sheet with one column per week for the next 13 weeks, add the cash you expect in each week (unpaid invoices by due date, regular sales) and subtract the cash going out (payroll, rent, suppliers, loan payments, tax). Each week's closing balance becomes the next week's opening balance. Update it weekly with actual figures. An AI assistant like zWork can build the first version from your bank export and invoice list.
---

Profit and cash are different things. A business can be profitable on paper and still miss payroll because a large customer pays late. A cash flow forecast shows, week by week, how much money will actually be in the bank, so a tight week is visible a month ahead instead of the day before.

A 13-week forecast (one quarter) is the common choice: far enough ahead to act, close enough to be fairly accurate.

## Step 1: what you need

- Today's balance in each business bank account.
- Unpaid customer invoices, with amounts and due dates.
- Bills you owe and regular payments: payroll dates, rent, loan repayments, subscriptions, tax payments.
- Last few months of bank transactions, to spot regular items you'd forget.

## Step 2: lay out the sheet

Weeks across the top in row 1, each as the real date the week starts, beginning with this week. Rows down the side:

| Week starting | Dec 21 | Dec 28 | Jan 4 | ... |
|---|---|---|---|---|
| **Opening balance** | 24,500 | | | |
| Customer payments | | | | |
| Other income | | | | |
| **Total in** | | | | |
| Payroll | | | | |
| Rent | | | | |
| Suppliers | | | | |
| Loan payments | | | | |
| Tax | | | | |
| Other costs | | | | |
| **Total out** | | | | |
| **Closing balance** | | | | |

Formulas:

- Total in: `=SUM(B3:B4)`
- Total out: `=SUM(B6:B11)`
- Closing balance: `=B2+B5-B12`
- Next week's opening balance: `=B13` (in C2), then fill right.

## Step 3: fill in the cash coming in

Put each unpaid invoice in the week you realistically expect payment, not the due date if that customer always pays late. If you have an invoice list with due dates, `SUMIFS` does it:

```
=SUMIFS(Invoices[Amount], Invoices[Expected date], ">="&B$1, Invoices[Expected date], "<"&B$1+7)
```

where `B$1` is that week's start date in row 1. Add regular sales you can count on, based on recent weeks. Be cautious: forecasting income too high is the most common mistake.

## Step 4: fill in the cash going out

Payroll and rent are known amounts on known dates. Supplier bills go in the week you'll pay them. Don't forget the lumpy ones: quarterly tax, annual insurance, equipment.

## Step 5: read it

Look along the **Closing balance** row. Add conditional formatting to turn any week below your safety level red (**Home > Conditional Formatting > Highlight Cells Rules > Less Than**). If a red week appears, you have time to:

- chase the invoices due before it (see [chasing unpaid invoices](/guides/chase-unpaid-invoices));
- move a supplier payment by agreement;
- delay a purchase;
- arrange a credit line before you need it.

## Step 6: keep it current

Every week: replace last week's forecast with what actually happened, roll a new week onto the end, and update expected payment dates. Fifteen minutes a week is enough. Comparing forecast with actual over time shows you which customers and costs you tend to misjudge.

## Let an AI assistant do the first version

The slow part is the first build: going through months of transactions to find every regular payment. With [zWork](/):

> Using bank_export_2026.csv and unpaid_invoices.xlsx in my Finance folder, build a 13-week cash flow forecast in Excel starting this Monday. Opening balance is $24,500. Find regular payments from the last six months of bank data and put them in the right weeks. Put each invoice in the week it's due, plus the customer's average days late. Highlight any week where the closing balance drops below $5,000, and list the assumptions you made on a second sheet.

Because the forecast is built from formulas, you can move one customer's payment a week later and watch every closing balance after it change. Check the assumptions sheet carefully: it's your forecast, and you know things the bank data doesn't. To refresh it every Monday, [schedule the job](/guides/schedule-recurring-ai-tasks).

## FAQ

### How is this different from a budget?

A budget plans income and spending for the year, often on an accrual basis. A cash forecast tracks when money actually moves in and out of the bank, week by week.

### Weekly or monthly?

Weekly for the next 13 weeks, because payroll and big payments land on specific days. Monthly is fine for a longer 12-month outlook.

### Does my accounting software do this?

Some, including QuickBooks and Xero, have cash flow tools. A spreadsheet is still useful when you want to model "what if this customer pays late" quickly, or when your software's view doesn't include everything.
