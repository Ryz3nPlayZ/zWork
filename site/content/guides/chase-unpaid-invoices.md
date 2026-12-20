---
title: How to chase unpaid invoices, with payment reminder email templates
description: A simple schedule for chasing overdue invoices, three payment reminder emails you can copy, and how to keep track of who has paid, by hand or with an AI assistant that drafts the reminders for you to approve.
kind: guide
updated: 2026-12-20
answer: Send an optional friendly note a few days before the due date, a polite reminder one to three days after it, a firmer one at about a week to ten days overdue, and a final notice at three to four weeks, each with the invoice number, amount, due date and a way to pay. Keep one list of open invoices so you know who to chase. An AI assistant like zWork can read that list every week, draft the right reminder for each overdue invoice, and wait for your OK before anything is sent.
---

Late payment is usually not malice. Invoices get lost in inboxes, sit in someone's approval queue or wait for a payment run. A clear, polite reminder sent on a predictable schedule fixes most of it. The hard part is doing it consistently when you have other work.

## A reminder schedule that works

| When | Tone | Goal |
|---|---|---|
| 3 days before the due date (optional) | Friendly | Make sure the invoice reached the right person |
| 1 to 3 days after the due date | Polite, matter of fact | Prompt payment, ask if anything is missing |
| About 7 to 10 days overdue | Firmer, direct | Ask for a payment date |
| About 3 to 4 weeks overdue | Final notice | State what happens next |

Adjust the timing to your payment terms and the relationship. A client you work with every week gets more patience than a one-off buyer. Whatever you choose, use the same schedule for everyone, so nobody feels singled out.

## What every reminder should include

- The invoice number and date.
- The amount due and the original due date.
- How to pay: bank details, payment link or check address. Make it one click or one copy if you can.
- The invoice attached again, so nobody has to search for it.
- A specific question that's easy to answer, such as "Could you let me know when this is scheduled?"

## Template 1: just past the due date

> **Subject:** Invoice [number] due [date]
>
> Hi [name],
>
> A quick reminder that invoice [number] for [amount] was due on [date]. I've attached it again in case it went astray.
>
> You can pay by [method]. If it's already on its way, thank you, and please ignore this.
>
> Thanks,
> [your name]

## Template 2: a week or so overdue

> **Subject:** Invoice [number] is now [n] days overdue
>
> Hi [name],
>
> I haven't yet received payment for invoice [number] ([amount]), which was due on [date]. Could you let me know when it's scheduled to be paid?
>
> If something is holding it up, such as a missing purchase order or a question about the work, tell me and I'll sort it out today.
>
> Invoice attached again. Payment details: [details].
>
> Thanks,
> [your name]

## Template 3: final notice

> **Subject:** Final notice: invoice [number], [amount] overdue since [date]
>
> Hi [name],
>
> Invoice [number] for [amount] is now [n] days past its due date, and I haven't had a reply to my earlier reminders on [dates].
>
> Please arrange payment by [date]. If it isn't received by then, I'll [pause further work / add the late fee set out in our terms / pass this to collections].
>
> If there's a problem with the invoice, reply to this email or call me on [number] before then and we'll resolve it.
>
> [your name]

Only mention late fees or collections if your contract or terms allow them, and follow through if you say you will.

## Keep one list of open invoices

Chasing works when you know, at a glance, what's open. A simple sheet is enough: client, invoice number, issue date, due date, amount, status, last reminder sent. Add a column for days overdue with `=IF([@Status]="Paid", 0, MAX(0, TODAY()-[@[Due date]]))` (format the column as Number) and sort by it every Monday. Your accounting software may already have an aged receivables report that gives you the same list.

## Automating reminders

Many invoicing tools can send automatic reminders. If yours does, turn them on. They work well for standard cases. Where they fall short is anything that needs judgment: a client who already replied with a payment date, a disputed line, an invoice paid in two parts.

An AI assistant can handle the judgment part as long as you review before anything is sent. With [zWork](/), which runs on your computer and connects to your email, you can set it up once:

> Every Monday at 9, read the open invoices sheet in my Finance folder. For each invoice that's overdue, check my email for any reply from that client since the last reminder. If they haven't replied, draft the right reminder based on how overdue it is, with the invoice number, amount and due date. Don't send anything; show me the drafts.

zWork [runs that on a schedule](/guides/schedule-recurring-ai-tasks), skips clients who already answered, and writes the drafts. Sending waits for your OK: by default zWork stops and asks before it sends an email, edits a file or deletes anything. You read the drafts, change what you like, and approve.

## FAQ

### How soon after the due date should I send a reminder?

Within a few days. The longer an invoice sits, the less urgent it looks to the person paying it.

### How many reminders should I send?

Usually three: just after the due date, about a week later, and a final notice. After that, a phone call or a formal step such as a letter is more effective than another email.

### Should I send reminders automatically?

For straightforward invoices, yes. For clients you have a relationship with, or invoices with any back and forth, have the reminder drafted automatically but read it before it goes.
