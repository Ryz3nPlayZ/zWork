---
title: How to rename and organize lots of files at once
description: Batch rename files and sort a cluttered folder on Mac and Windows with built-in tools, PowerToys, and an AI assistant that can rename files by what's inside them.
kind: guide
updated: 2026-12-21
answer: On a Mac, select the files in Finder, right-click and choose Rename to add text, replace text or number them in sequence. On Windows, select them in File Explorer and press F2 to number them, or use Microsoft PowerToys PowerRename for find-and-replace across names. When names should come from what's inside each file, such as the invoice number or the date on a scan, an AI assistant like zWork can read the files, propose new names and folders, and rename only after you approve.
---

Downloads folders fill up with `scan0042.pdf`, `IMG_2381.jpg` and `invoice (3).pdf`. Renaming a few by hand is fine. For hundreds, use a batch tool, and decide on a naming pattern first.

## Pick a naming pattern first

A good pattern sorts correctly and tells you what's in the file without opening it:

```
2026-12-03 Acme invoice 1042.pdf
2026-12-03 Staples receipt.pdf
2026-Q4 Board report v2.docx
```

- **Start with the date as YYYY-MM-DD** so files sort in date order.
- Then **who** (client, supplier), then **what** (invoice, contract, receipt), then any number.
- Avoid characters some systems reject: `/ \ : * ? " < > |`.

## On a Mac: Finder's built-in rename

1. Select the files in Finder.
2. Right-click and choose **Rename**.
3. Pick one of three modes:
   - **Replace Text:** change `scan` to `Receipt` in every name.
   - **Add Text:** add a prefix or suffix, such as `2026-12 `.
   - **Format:** a base name plus a number or date, such as `Receipt 1`, `Receipt 2`.
4. Click **Rename**. Undo with **Cmd+Z** if it's wrong.

For more complex rules, the Shortcuts app has a **Rename File** action you can loop over a folder.

## On Windows: File Explorer and PowerRename

**Quick numbering:** select the files, press **F2**, type a name and press Enter. Windows names them `Receipt (1)`, `Receipt (2)` and so on.

**Find and replace with rules:** install Microsoft PowerToys (free, from Microsoft) and use **PowerRename**. Select files, right-click, **Rename with PowerRename**, then search and replace in names, with a live preview of every new name before you apply it. It supports regular expressions for advanced patterns.

## Sorting a messy folder

Renaming is half the job; the other half is folders. A simple structure for business paperwork:

```
Finance/
  2026/
    Invoices sent/
    Bills/
    Receipts/
    Bank statements/
Clients/
  Acme/
  Brightline/
```

Sort by **Kind** or **Date Added** in Finder or File Explorer to move groups of files quickly. On Windows, File Explorer's search box with `kind:document datemodified:last month` narrows things down.

## When names depend on what's inside the file

Built-in tools rename by patterns. They can't read a scanned PDF and see that it's Acme's invoice 1042 from December 3. That's where an AI assistant helps. With [zWork](/):

> Look at every PDF and image in my Downloads folder. For invoices, receipts and statements, read each one and propose a new name like "2026-12-03 Acme invoice 1042.pdf" and a folder under Finance/2026 (Invoices sent, Bills, Receipts or Bank statements). Show me the full list first; don't move or rename anything until I say so.

zWork reads the files on your computer, gives you the list to check, and renames and moves files only after you approve, because by default it asks before changing or moving files. Once the folder is tidy, a weekly job can keep it that way; see [scheduling AI tasks](/guides/schedule-recurring-ai-tasks).

## FAQ

### Can I undo a batch rename?

In Finder, **Cmd+Z** right after renaming. In Windows File Explorer, **Ctrl+Z**. PowerRename's preview helps you avoid needing to. For big jobs, copy the folder first.

### Will renaming files break links in other documents?

It can. Excel formulas that link to other workbooks and shortcuts point at the old name. Rename before you link, or update the links afterwards.

### How do I rename photos by the date they were taken?

The date taken is stored inside the photo (EXIF data). Photo apps like Adobe Bridge or the free ExifTool can rename by it; an AI assistant can also read it and rename for you.
