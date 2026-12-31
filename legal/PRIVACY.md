# zWork Privacy Policy

**Last updated: December 31, 2026**

This policy covers the zWork desktop app, the zWork web app (app.tryzwork.app) and zWork accounts. It says what information leaves your computer, who gets it, how long it is kept and how to have it deleted. "We" and "us" mean zWork.

## The short version

- Your files, chat history and API keys are stored on your computer.
- To answer you, zWork sends your message, and whatever it needs to read for the job, to an AI model.
- If you use your own AI key, that goes straight to the AI company you picked. We don't receive it.
- If you use zWork's own AI models, it passes through our server, and we keep a copy of the text.
- We don't sell your information or show ads.

## What stays on your computer

- **Chats, projects, notes and settings** made in the desktop app.
- **Your files.** zWork reads and changes them on your computer. Parts it needs for a job are sent to the AI model, as described below.
- **Your own API keys.** They are saved in a file on your computer and sent only to the AI company they belong to.
- **Meeting recordings and dictation.** Audio is turned into text on your computer. If you ask zWork to work with that text, the text is sent to the AI model.
- **Log files**, unless you choose to send them to us.

## What we receive

### Your account

If you sign in, we store your email address, name, profile picture if you use Google sign-in, and your plan. If you sign up with a password, we store a scrambled (hashed) version of it, never the password itself. You can use the desktop app without an account if you bring your own AI key.

### Chats that use zWork's own AI models

When you pick one of zWork's hosted models, each request passes through our server on its way to the AI model. We save the text of the request and, in some cases, the reply. A request can include your messages, earlier messages in the chat, and text from files, emails or web pages zWork read for the job. Images are removed from the saved copy. We also save the time, the model, the number of tokens used, the app version and your operating system.

We use this to run the service, apply plan limits, find and fix problems, and prevent abuse.

Chats in the web app are also stored on our server so you can open them again.

### Group chats with other people

Messages are encrypted on your computer before they are sent. Our server stores and passes on the encrypted messages and can't read them. We can see who is in a group chat and when messages are sent. If a crew member in the group uses one of zWork's hosted models, the request it sends to the model is handled as described above.

### Usage information

By default, zWork sends us information about how the app is used: when it is opened, which screens and buttons are used, the app version and your operating system. This can include the label of an item you click. If you are signed in, it is linked to your account, including your email address and name. Turn it off in Settings → Privacy.

### Error reports

By default, when something breaks, zWork sends us the kind of error, the AI company involved, the app version, your operating system, a random ID for your installation and the error text. Keys, email addresses, folder paths and file names are removed first. Turn it off in Settings → Privacy.

### Problems you report

If you report a problem ("Send logs" in older versions), zWork sends us what you wrote, which part of the app you were in, your email address if you add it, and zWork's log files, with keys and chat text removed.

### Replies you report

If you press "Report this reply" under a reply, zWork sends us that reply, the reason you pick, your note and the name of the AI model. It doesn't send your question or the rest of the chat.

### Payments

Stripe handles payments. We store your Stripe customer number and the state of your subscription. We never receive your full card number.

## Who else receives information

- **AI companies.** With your own key, the company you picked receives your requests. With zWork's hosted models, requests go through OpenRouter to the company that runs the model. These companies handle requests under their own policies, and some, including providers of free models, may keep them or use them to improve their models.
- **Apps you connect.** When you connect an app such as Gmail, Google Calendar or Notion, zWork uses it to do what you ask. Many of these connections run through Composio, which holds the sign-in for them.
- **PostHog** receives the usage information described above.
- **Stripe** handles payments.
- **Google** is involved if you sign in with Google.
- **GitHub** is contacted by the desktop app to check for and download updates.
- **Hosting and email companies** run our server and website and deliver account emails for us.
- **Websites and data services** zWork visits for a job see a normal request from your computer.

We may also share information if the law requires it, or to protect people's safety or our legal rights. We don't sell personal information.

## How long we keep it

- **Account information:** until you delete your account.
- **Saved text of requests to zWork's hosted models:** until you delete your account or ask us to delete it.
- **Web app chats:** until you delete them or your account.
- **Group chats with other people:** until everyone has left the group. What you wrote in them goes when you delete your account.
- **Problems, logs and replies you report:** 30 days.
- **Error reports:** grouped by type and deleted 30 days after that error was last seen.
- **Usage information:** until you ask us to delete it, or until PostHog's own time limit is reached. Deleting your account takes your name and email off your profile there.

## Your choices

- **Use your own AI key**, or a model that runs on your computer, so your chats don't pass through our server.
- **Turn off** usage information and error reports in Settings → Privacy.
- **Hide keys and card numbers.** zWork replaces API keys, card numbers and social security numbers it recognizes with stand-ins before a message leaves your computer. This is on by default. It can miss some, so check before sharing anything sensitive.
- **Delete what's on your computer** by deleting your chats in the app.
- **Delete your account** in Settings → Account. That ends your plan and removes what our server holds about you. Stripe keeps its record of your payments, and we keep counts of past requests (the model, the size and the cost) without your name or any text. Backups of our database can hold a copy for up to 14 more days.
- **See, correct, export or delete** the information we hold about you by emailing [privacy@tryzwork.app](mailto:privacy@tryzwork.app) from the address on your account.

Depending on where you live, for example the EU, the UK or California, the law may give you more rights over your information, including the right to complain to your local data protection authority. Email us to use them.

## Security

Connections to our server, AI companies and connected apps are encrypted. Your own API keys are saved in a file on your computer that is meant for your user account only. No system is perfectly secure, so we can't promise that information will never be accessed without permission.

## Children

zWork is not for children under 13, or under 16 in the EU. We don't knowingly collect their information. If you think a child has given us information, email us and we will delete it.

## Changes to this policy

When we change this policy, we update the date at the top. If a change is important, we will also tell you in the app or by email.

## Contact

Questions or requests: [privacy@tryzwork.app](mailto:privacy@tryzwork.app)
