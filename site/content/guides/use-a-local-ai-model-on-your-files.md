---
title: How to use a local AI model on your own files
description: Run an AI model on your own computer with Ollama so documents never leave it, what hardware you need, which jobs local models handle well, and how to use one with zWork.
kind: guide
updated: 2026-12-21
answer: Install Ollama from ollama.com, download a model with a command such as ollama pull followed by the model name, and point an app that supports Ollama at it. The model runs on your computer, so the text of your documents never goes to an AI company. Smaller models run on a laptop with 16 GB of memory; larger ones need more. Local models handle summaries, sorting and drafting well and are slower and less reliable than the best cloud models on long, multi-step jobs. zWork can use an Ollama model for everything it does.
---

Most AI assistants send what you type, and the files you share, to an AI company's servers. For many jobs that's fine. For client files, contracts, health or payroll data, you may prefer that nothing leaves your machine. A local model makes that possible.

## What "local" means

A local model is an AI model that runs entirely on your computer. The model file (a few gigabytes) sits on your disk, and your computer's memory and processor do the work. No account, no per-message cost, and it works offline. The trade-off is that the best local models you can run on a laptop are smaller than the largest cloud models.

## What you need

- **Memory:** the model has to fit. As a rough guide, models around 7 to 8 billion parameters run on 16 GB of memory; 30 billion and up want 32 GB or more. Apple silicon Macs work well because memory is shared with the graphics processor.
- **Disk space:** a few gigabytes per model.
- **Patience on older machines:** answers come word by word, faster on newer hardware.

## Step 1: install Ollama

Ollama is a free app that downloads and runs open models.

1. Download it from [ollama.com](https://ollama.com) for Mac, Windows or Linux and install it.
2. Open a terminal (Terminal on Mac, PowerShell on Windows) and download a model, for example:

```
ollama pull llama3.1:8b
```

3. Try it: `ollama run llama3.1:8b` and type a question. Type `/bye` to quit.

Ollama's website lists the models available and their sizes. Newer and better open models come out often, so check the list rather than relying on any one recommendation.

## Step 2: use it from an app

Typing in a terminal isn't how you want to work on documents. Many apps can use Ollama as their AI model, so the app handles your files and the model stays local. Ollama runs quietly in the background and the app talks to it on your computer.

## Using a local model with zWork

[zWork](/) can use an Ollama model for any job, though small models struggle with long, multi-step ones (more on that below). In zWork's settings, add Ollama as the provider; zWork lists the models you've downloaded and can download new ones for you. Then pick the local model in the chat box.

From there, jobs work the same way as with a cloud model:

> Read the contracts in Clients/Acme and list each one's renewal date, notice period and fees in an Excel table.

zWork opens the files on your computer and the model reading them is on your computer too, so the documents' text never leaves it. See [using AI on your files without uploading them](/guides/ai-on-your-files-without-uploading) for how the other options compare.

## Which jobs suit local models

Good fits:

- summarizing documents and emails;
- extracting fields from invoices and forms into a table;
- sorting, tagging and renaming files;
- drafting routine emails and notes.

Harder for small local models:

- long jobs with many steps that each depend on the last;
- complex spreadsheet logic or analysis across many files;
- anything where the best possible writing quality matters.

A practical setup is to use a local model for sensitive files and a cloud model, through zWork's hosted models or [your own key](/guides/bring-your-own-ai-key), for everything else. zWork lets you switch per chat.

## FAQ

### Is a local model really private?

The model runs on your computer and doesn't need the internet to answer. What stays private then depends on the app around it: check that the app itself doesn't send your files elsewhere. zWork keeps files on your computer and, with a local model, sends their text nowhere.

### Is it free?

Ollama and most open models are free to download and use; check each model's license for commercial use. The cost is your hardware and electricity.

### Can I use LM Studio instead of Ollama?

LM Studio is another popular app for running local models, with a graphical interface. Whether an app can use it depends on the app; zWork's built-in local option is Ollama.
