---
title: How to automate a weekly status report
description: Stop rebuilding the same weekly report. Set up a template, decide where each number comes from, and have the report assembled automatically from your spreadsheets and email, by hand with Excel or with an AI assistant on a schedule.
kind: guide
updated: 2026-12-20
answer: Fix the layout first (a short template with the same sections every week), write down where each section comes from (a spreadsheet, a tracker, your sent email), and pull those sources together the same way each time. Spreadsheet formulas and Power Query can refresh the numbers; the summary sentences are where most of the time goes. An AI assistant like zWork can read the sources every Friday, fill the template as a Word or Excel file and draft the email, waiting for your OK before it's sent.
---

A weekly report takes an hour or two not because any one part is hard, but because it means opening five places, copying numbers, and writing the same kinds of sentences again. Automating it is mostly about making the report predictable.

## 1. Fix the template

Readers skim weekly reports. A fixed shape helps them and makes the report easier to produce. A good default:

1. **Summary:** three to five sentences on what changed this week.
2. **Numbers:** the same handful of figures every week, with last week's next to them.
3. **Done this week:** short list.
4. **Next week:** short list.
5. **Risks or help needed:** only if there are any.

Save it as a Word document or an Excel sheet with these headings and nothing else. Don't redesign it every week.

## 2. Write down where each part comes from

Next to each section, note its source. For example:

| Section | Source |
|---|---|
| Numbers | Sales tracker spreadsheet, "This week" tab |
| Done this week | Tasks marked done in the project tracker, plus sent emails to clients |
| Next week | Calendar for next week, open tasks |
| Risks | Anything flagged in client emails |

If a section has no clear source, that's the part that will always be manual. It's often worth creating one, such as a column in the tracker for "blocked".

## 3. Automate the numbers

The numbers are the easiest part to automate with spreadsheet tools alone:

- Keep raw data on one sheet and the report figures on another, built with `SUMIFS`, `COUNTIFS` and dates relative to today, for example `=SUMIFS(Sales[Amount], Sales[Date], ">="&TODAY()-7)`.
- If the data arrives as an export each week, load it with Power Query (**Data > Get Data > From File**) and click **Refresh** instead of pasting.
- Keep a small history table with one row per week, so "versus last week" is a lookup rather than a memory.

## 4. The writing is the slow part

Turning the numbers and a week of emails into a few clear sentences is what takes the time, and it's what spreadsheet formulas can't do. This is the part AI models are good at, provided they can see your actual sources rather than a summary you typed.

With [zWork](/), an AI assistant that runs on your computer, you can describe the report once:

> Every Friday at 3pm, build my weekly client report. Use the template "Weekly report.docx" in my Reports folder. Take the numbers from the "This week" tab of sales-tracker.xlsx and compare them with last week. List what we finished from my sent emails to clients this week. Save it as a new Word file named with this week's date, then draft an email to my manager with the summary and the file attached, and wait for me before sending.

zWork [runs it on that schedule](/guides/schedule-recurring-ai-tasks) while the app is open (it keeps running from the menu bar or system tray). It works on the files on your computer and writes a real `.docx`, connects to your email through a one-click connector, and stops to ask before anything is sent. You read the draft, fix a sentence if needed, and approve.

The first run is worth watching. If a section comes out wrong, say what to change ("put the numbers in a table", "leave internal emails out") and zWork remembers it for the following weeks.

## Tips that make any version better

- **Same day, same time.** A report that always arrives Friday afternoon gets read.
- **Show the change, not just the number.** "Signed 4 new clients (3 last week)" is more useful than "4".
- **Keep a log.** Saving each week's report as its own dated file makes it easy to look back, and gives the next report context.
- **Cut sections nobody reads.** Ask readers once a quarter.

## FAQ

### Can Excel send a weekly report automatically?

Excel itself doesn't send email on a schedule. You can combine it with Power Automate (on Microsoft 365) or a script, or use an assistant that can open the workbook and send the email for you.

### What should a weekly status report include?

A short summary, the same few key numbers each week with the previous week for comparison, what was done, what's next, and any risks or requests for help.

### How long should a weekly report be?

Short enough to read in two minutes. If it runs past a page, move detail to an attachment.
