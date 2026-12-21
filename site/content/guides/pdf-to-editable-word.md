---
title: How to convert a PDF to an editable Word document
description: Turn a PDF, including a scanned one, into a Word document you can edit, using Word itself, Google Docs or Acrobat, and how to fix the layout problems conversion usually causes.
kind: guide
updated: 2026-12-21
answer: In Microsoft Word, choose File > Open and pick the PDF; Word converts it into an editable document. Google Docs does the same with Open with > Google Docs from Drive, and Adobe Acrobat's Export PDF keeps layout best. Scanned PDFs need text recognition (OCR) first, which Acrobat and Google Docs include. If you only need the content in a new layout, an AI assistant like zWork can read the PDF and write a clean .docx from it.
---

PDFs are made for reading, not editing. Converting one back to Word works well for simple documents and less well for complex layouts. The method depends on what you have and what you need.

## First: is it a real PDF or a scan?

Try to select a sentence. If the text highlights word by word, the PDF contains text and converts well. If nothing selects, or the whole page highlights as one block, it's a picture of a page and needs OCR (optical character recognition) to become text.

## Option 1: Microsoft Word

1. In Word, **File > Open** and choose the PDF.
2. Word warns that it will convert the PDF into an editable document. Click **OK**.
3. Save the result as `.docx`.

Word handles text, headings, simple tables and images well. Multi-column layouts, forms and complex tables may shift. Word also tries to recognize text in scanned PDFs, with mixed results.

## Option 2: Google Docs (free)

1. Upload the PDF to Google Drive.
2. Right-click it and choose **Open with > Google Docs**.
3. Google converts it, including OCR for scans. Then **File > Download > Microsoft Word (.docx)**.

Google Docs is good at extracting text, including from scans, but drops much of the original formatting.

## Option 3: Adobe Acrobat

Acrobat's **Export PDF > Microsoft Word** gives the most faithful layout and includes OCR for scans. It's part of the paid Acrobat plans; check Adobe's site for what the free Acrobat Reader includes.

## Fixing the result

Converted documents often need tidying:

- **Line breaks in the middle of sentences:** use Find & Replace with `^p` (paragraph mark) to clean them, carefully.
- **Text boxes everywhere:** some converters put each block in a text box. Copy the text out into normal paragraphs.
- **Fonts:** select all and apply one style (Normal) to reset odd fonts, then reapply headings.
- **Tables:** check that columns line up; conversion sometimes splits one table into several.

For a short document, it's often faster to copy the text into a fresh Word file with your own template.

## When you need the content, not the layout

Often the goal isn't a copy of the PDF but its content in your format: a supplier's PDF quote turned into your quote template, an old PDF policy rewritten into the current Word style. An AI assistant can do that directly. With [zWork](/):

> Read "Terms 2019.pdf" in my Policies folder (it's a scan). Write the full text into a new Word document using "Company template.docx", with proper headings for each section and numbered clauses. Keep the wording exactly as it is, and mark any word you couldn't read clearly.

zWork reads the PDF where it is, including scanned pages, and writes a real `.docx` you can open in Word. Asking it to keep the wording exact and flag unclear words matters for anything legal. For pulling numbers out of PDFs into a spreadsheet instead, see [PDF invoices to Excel](/guides/pdf-invoices-to-excel).

## FAQ

### Can I convert a PDF to Word for free?

Yes: Word itself (if you have it), Google Docs, and the macOS Preview app for copying text out. Free online converters exist, but be careful uploading anything confidential to a website you don't know.

### Why does my converted document look wrong?

PDFs record where every piece of text sits on the page, not how paragraphs and tables are structured. Converters have to guess the structure, and complex layouts confuse them.

### Can I edit a PDF without converting it?

For small changes, yes: Acrobat and some PDF editors let you edit text in place, and Preview on Mac can add text and signatures. Conversion is better for larger rewrites.
