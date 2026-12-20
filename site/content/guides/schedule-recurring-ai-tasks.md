---
title: How to make an AI assistant do a task every week
description: The ways to schedule recurring AI tasks in December 2026, with ChatGPT scheduled tasks, Claude Cowork and zWork, what each can reach when it runs, and how to set up a weekly job that's safe to leave alone.
kind: guide
updated: 2026-12-20
answer: Several AI assistants can now run a task on a schedule. ChatGPT's scheduled tasks are good for reminders, research and anything that only needs the web and connected apps. Claude Cowork and zWork can also schedule work on files. zWork runs the job on your computer, on your own folders, writes real Excel and Word files and asks before anything is sent; its schedules run while the app is open. Whichever you use, write the instruction as if for a new colleague, watch the first run, and keep approval on for anything that sends or deletes.
---

Most office work that eats a week is repeated work: the Monday report, the month-end expense sheet, the Friday round of invoice reminders. An AI assistant that only answers when you type is useful for one-off questions. For repeated work you want it to run on its own, at a set time, and leave the result somewhere you'll see it.

## What scheduling options exist

As of December 2026:

| Assistant | Scheduling | Works on files on your computer | Notes |
|---|---|---|---|
| ChatGPT scheduled tasks | Yes, one-time or recurring | Tasks set up in a chat run in OpenAI's cloud; check OpenAI's help for tasks on your computer | Limits on active tasks and how often they run depend on the plan |
| Claude Cowork | Yes, on paid plans | Yes, when a task is tied to a folder on your computer | Tasks not tied to a folder can run while your computer is asleep |
| zWork | Yes; up to 3 active on Free, unlimited on Pro | Yes, it works in your folders directly | Runs while zWork is open (menu bar or tray); a missed run happens once when it's back |

Details change often, so check each product's help pages before you choose: [ChatGPT scheduled tasks](https://help.openai.com/en/articles/10291617-tasks-in-chatgpt) and [Cowork scheduled tasks](https://support.claude.com/en/articles/13854387-schedule-recurring-tasks-in-claude-cowork).

The practical question is where your inputs live. If the job only needs the web or connected apps (summarize the news, check a price, digest an inbox), a cloud task is fine. If it starts from a folder of exports, PDFs or a spreadsheet template on your computer, you want an assistant that can open those files.

## How to write a weekly job that works

A scheduled job runs without you watching, so the instruction has to stand on its own. A good one covers:

1. **When:** "Every Monday at 8am", "on the first working day of the month".
2. **Inputs:** exactly which files, folders, inboxes or sheets to read. "The newest CSV in Downloads/Bank" beats "my bank export".
3. **Output:** the file type, name and location. "Save as an Excel file named Expenses YYYY-MM in Finance/Reports."
4. **Rules:** what to include or leave out, the categories, the tone of any email.
5. **Stops:** what must wait for you. "Draft the emails but don't send them."

For example, in [zWork](/):

> Every Monday at 8am, read last week's orders from orders.xlsx in my Shop folder, and make a one-page Word summary: total orders, revenue compared with the week before, the five best-selling products, and any order still unshipped after three days. Save it in Shop/Weekly as "Week of [date].docx". Then draft an email to me with the three most important points.

## Watch the first run, then let it go

Run the job once by hand before you schedule it. Check:

- Did it read the right files, and all of them?
- Are the numbers right? Compare two or three against the source.
- Is the output where you asked, with the right name?
- Did it stop where you told it to?

Fix the instruction rather than the output. When the first run is right, the schedule just repeats it. In zWork, you can also tell it what to change in plain words ("leave refunds out", "use a table for the numbers"), and it remembers for next time.

## Keep a brake on

An assistant that can send email and delete files needs one. zWork stops and asks before it sends, edits or deletes anything by default, and each scheduled run's steps are shown, so you can see what it read and what it changed. You can loosen that from the chat box once you trust a job. For anything that goes to clients or touches money, keep sending behind your approval.

## FAQ

### Does my computer need to be on for a scheduled AI task?

For tasks that use files on your computer, yes, with any assistant. zWork runs schedules while it's open, including from the menu bar or system tray with the window closed, and runs a missed job once when the computer wakes. Cloud tasks (ChatGPT tasks set up in a chat, or Cowork tasks not tied to a folder) don't need your computer.

### Can ChatGPT run a task every week?

Yes, ChatGPT supports recurring scheduled tasks. Tasks set up in a chat run in OpenAI's cloud, so they suit jobs that don't need files from your computer.

### Is it free?

ChatGPT includes a small number of scheduled tasks on its free plan. zWork's free plan includes up to 3 active schedules, with unlimited schedules on Pro. See [zWork pricing](/pricing).
