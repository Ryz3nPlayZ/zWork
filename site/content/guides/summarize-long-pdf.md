---
title: How to summarize a long PDF with AI, and check the summary
description: Summarize contracts, reports and long PDFs with AI without missing what matters, with prompts that work, how to handle scanned pages and very long files, and how to check the result.
kind: guide
updated: 2026-12-21
answer: Give the AI the whole PDF, tell it who the summary is for and what decisions it supports, and ask for page references next to each point. For a contract, ask for specific items such as dates, amounts, obligations and termination terms instead of a general summary. Then check two or three points against the pages cited. zWork reads PDFs, including scanned ones, from a folder on your computer and can summarize one file or a whole folder into a Word document.
---

"Summarize this PDF" is one of the most common things people ask an AI to do, and one of the easiest to get subtly wrong. The model will always produce something that reads well. Whether it caught the clause that matters depends on how you ask and whether you check.

## Ask for the summary you actually need

A generic summary flattens everything to the same level. Tell the AI three things:

1. **Who it's for.** "For me, before a call with the supplier" or "for a manager who won't read the report".
2. **What it's for.** "To decide whether to renew" or "to find what changed from last year's version".
3. **What to pull out.** The specific items that matter for that decision.

Compare:

> Summarize this contract.

with:

> Summarize this supplier contract for me before renewal. List: the term and renewal date, notice period to cancel, price and how it can increase, payment terms, minimum commitments, liability limits, and anything unusual compared with a standard services agreement. Give the page number for each point.

The second gets you something you can act on, and the page numbers let you check it.

## Useful prompts by document type

- **Contract or terms:** dates, money, obligations on each side, how to exit, penalties, anything one-sided.
- **Report or study:** the main finding in one sentence, the evidence for it, the limitations the authors admit, and what it means for your decision.
- **Board pack or long update:** decisions requested, numbers that changed, risks raised.
- **Policy or manual:** what changed, what you have to do differently, deadlines.

## Scanned PDFs and very long files

If you can't select text in the PDF, it's a scan. Some AI tools only read the text layer and will return nothing or nonsense; others read the page images. Check that your tool handles scans, or run OCR first.

Very long documents (hundreds of pages) can exceed what a model reads at once. Good tools handle this by reading in sections and combining the results. If yours doesn't, split the PDF by chapter and summarize each, then summarize the summaries.

## Check the summary

Three quick checks catch most problems:

- **Spot-check citations.** Open two or three of the cited pages and confirm the point is really there and means what the summary says.
- **Look for what's missing.** Skim the table of contents. Is there a section the summary never mentions?
- **Check numbers and dates exactly.** These are where a wrong digit costs money.

## Summarizing with zWork

[zWork](/) runs on your computer and reads PDFs where they are, including scanned pages, so there's nothing to upload and no file-size limit. It can also work across a folder:

> Read every PDF in Contracts/Suppliers. For each, give me the supplier, renewal date, notice period and annual cost, with page numbers. Put the results in one Excel table sorted by renewal date, and write a one-page Word summary of anything renewing in the next 90 days.

You get a real `.xlsx` and `.docx`. Only the text needed for each step goes to the AI model you chose, or nowhere if you [use a local model](/guides/use-a-local-ai-model-on-your-files). For reading the numbers out of invoices specifically, see [PDF invoices to Excel](/guides/pdf-invoices-to-excel).

## FAQ

### Can AI summaries be trusted?

They're a fast first read, not a replacement for reading what matters. Ask for page references and check the important points. Models can occasionally state something the document doesn't say.

### Is it safe to summarize confidential documents with AI?

Check where the text goes. Cloud chat tools send the file to the provider. With zWork the file stays on your computer and the text goes only to the model you picked; a local model keeps everything on your machine. Your company's policy on AI tools comes first.

### What about summarizing several PDFs into one?

Ask for a comparison table rather than separate summaries: the same fields for each document, side by side. It makes differences visible at a glance.
