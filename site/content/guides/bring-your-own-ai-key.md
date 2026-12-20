---
title: Bring your own AI key: what it means and what it costs
description: What "bring your own key" (BYOK) means for AI apps, how to get an API key from Anthropic, OpenAI or Google, how pay-as-you-go pricing compares with a monthly subscription, and how to keep the key safe.
kind: guide
updated: 2026-12-20
answer: Bring your own key means an app uses your account with an AI provider such as Anthropic, OpenAI or Google, through an API key you create, instead of the app's own subscription. You pay the provider directly for what you use, usually per million tokens, and the app itself can be free. It's often cheaper for light or bursty use, gives you more choice of models, and sends text straight to the provider you picked. zWork is free with your own key and has no message limits beyond your provider's.
---

Many AI apps now ask, somewhere in settings, for an "API key". That's the "bring your own key" model. It changes who you pay, what it costs and where your data goes.

## What an API key is

An API key is a long secret string that lets software use your account with an AI provider. When an app has your key, its requests to the model are billed to you and go to the provider under your account's terms. It's like giving an app your own phone line instead of using theirs.

## How to get a key

Each provider has a developer console where you sign up, add a payment method or prepaid credit, and create a key:

- **Anthropic (Claude models):** the Claude Console, under API keys.
- **OpenAI (GPT models):** the OpenAI platform dashboard, under API keys.
- **Google (Gemini models):** Google AI Studio, under Get API key.
- **OpenRouter:** one key that reaches models from many providers.

Copy the key once when it's created (most consoles only show it once) and paste it into the app's settings.

## What it costs

API usage is billed per token, a unit of text a bit shorter than a word, with separate prices for text sent to the model (input) and text it writes (output). Prices are listed per million tokens on each provider's pricing page and differ a lot between models: small, fast models cost a fraction of the largest ones.

What that means in practice:

- **Light, occasional use** often costs less than a monthly subscription.
- **Heavy daily use with the largest models** can cost more than a subscription. Agent tasks that read many files use more tokens than a short chat.
- **You control the ceiling.** Set a monthly spending limit in the provider's console, and check its usage page after the first week.

## Why people choose it

- **Pay for what you use**, with no fixed monthly fee for the app.
- **Choice of model.** Use the best model for a hard job and a cheap one for routine steps.
- **Data terms you chose.** Text goes from your computer straight to the provider, under the agreement you have with them. API terms are often stricter about training on your data than free consumer plans; check your provider's policy.
- **No app message caps.** Your limits are the provider's rate limits.

## Keep your key safe

- Treat it like a password. Don't paste it into chats, emails or shared documents.
- Use a separate key per app, so you can revoke one without breaking the others.
- Set a spending limit.
- Revoke and replace a key you think has leaked.

## Using your own key with zWork

[zWork](/) is free to use with your own key, with every tool, skill and connector included and no message limits beyond your provider's. Add a key from Anthropic, OpenAI, Google, DeepSeek or OpenRouter in settings, reuse the Anthropic key Claude Code already has on your computer, or point zWork at a local model. You can also skip keys entirely and use zWork's hosted models, free from a shared pool or with more capacity on [Pro and Max](/pricing).

Your files stay on your computer either way; see [using AI on your files without uploading them](/guides/ai-on-your-files-without-uploading) for what's sent where.

## FAQ

### Is bring your own key cheaper than ChatGPT Plus?

For many people, yes, especially with mid-sized models and moderate use. For heavy all-day use of the largest models it can cost more. Set a spending limit and check the usage page after a week to see where you land.

### Can I use my ChatGPT Plus or Claude Pro subscription as an API key?

No. Consumer subscriptions and API accounts are billed separately. zWork can reuse an API key already set up for Claude Code on your computer, but not a Pro or Max subscription.

### What happens if my key runs out of credit?

Requests fail until you add credit or raise the limit. The app should show an error rather than silently switch to something else.
