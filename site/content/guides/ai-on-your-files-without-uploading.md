---
title: How to use AI on your files without uploading them
description: What actually happens to your documents when you use an AI assistant, the difference between uploading files, a desktop assistant and a local model, and how to choose for spreadsheets, invoices and client documents.
kind: guide
updated: 2026-12-20
answer: Use an AI assistant that runs on your computer and opens files where they are, instead of a chat site you upload to. The assistant still sends the text it needs to an AI model, so you choose who that is, the assistant's own hosted model or a provider you have an account with, or run a local model so nothing leaves your computer at all. zWork works this way: files stay in your folders, it works through whole folders with no upload limit, and it supports hosted models, your own key or local models.
---

"Don't upload client files to a chatbot" is common advice, and for good reason. But "use AI on my files" can mean three quite different setups, and the privacy and convenience differ a lot between them.

## Three ways AI can work with your files

### 1. You upload files to a website

You drag a spreadsheet into a chat site. The whole file is copied to the provider's servers and usually stored with the conversation. You get an answer in the chat, often a table you then copy back into Excel. Uploads have size and count limits, so a folder of 300 PDFs means many rounds.

**Good for:** a quick question about one document that isn't sensitive.

### 2. A desktop assistant opens files on your computer

The assistant is an app on your computer. It opens the files in place, reads what it needs, and saves results back to your folders as real files. To think, it still sends text to an AI model: typically the parts of a file the current step needs, not the whole folder at once. Who receives that text depends on the model you pick:

- the app's own hosted models (text passes through the app company's servers on the way to the model provider);
- a provider you have an account with, using [your own API key](/guides/bring-your-own-ai-key), so the text goes straight from your computer to that provider under your agreement with them;
- a local model running on your computer (see below).

**Good for:** recurring work on real files: exports, invoices, reports, templates.

### 3. A local model on your computer

Tools such as Ollama and LM Studio run open AI models on your own machine. Nothing leaves your computer. The trade-off is quality and speed: local models are smaller than the big hosted ones, need a reasonably powerful computer, and are slower on long jobs. They're improving quickly and are fine for many classification and extraction tasks.

**Good for:** confidential material, or anyone who'd rather not send text to any company.

## Questions to ask before you choose

- **Where does the file go?** Uploaded and stored, or opened on your computer?
- **Who receives the text?** Which company's model, and under whose terms?
- **Is it used for training?** Check the provider's data policy for your plan; API and business plans often differ from free consumer plans.
- **Is it kept?** For how long, and can you delete it?
- **What comes back?** A chat reply you copy, or a real file saved where you need it?

## How zWork handles your files

[zWork](/) is an open-source desktop assistant for Mac, Windows and Linux. It's built around option 2, with option 3 available:

- Files are opened and saved on your computer. There's nothing to upload, and it can work through a whole folder of PDFs, exports or documents.
- Only the text a step needs goes to the model. With your own key it goes straight to that provider (Anthropic, OpenAI, Google and many others). With zWork's hosted models it passes through zWork's servers on the way.
- You can point it at a local model instead, so nothing leaves your computer.
- It asks before it edits, deletes or sends anything, and shows each step, so you can see which files it opened.
- The code is [open source](/open-source), so what it sends is checkable, not just promised.

For example:

> Read the contracts in my Clients/2026 folder and make an Excel sheet with each client's name, contract start date, renewal date and notice period. Don't change any of the files.

## FAQ

### Is it safe to use AI on confidential documents?

It can be, with the right setup. Avoid uploading confidential files to consumer chat sites. Use an assistant that works on your computer with a provider whose data terms you accept, or a local model for the most sensitive material, and follow your company's policy.

### Does a desktop AI app send my whole file to the AI?

Not necessarily the whole file at once, but it sends the text it needs to do the job, which for a summary may be most of the document. The only way to send nothing is a local model.

### Can I use ChatGPT or Claude without uploading files?

Their desktop apps can work with some local files depending on the product and plan. Third-party desktop assistants such as zWork can also use Claude, GPT and Gemini models through your own key, while the files themselves stay on your computer.
