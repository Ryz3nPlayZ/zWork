# Running zWork on the user's own ChatGPT or Claude subscription: what the terms allow

Researched 2026-12-06. All links were read on 2026-12-06 unless marked otherwise.

Question: zWork is a desktop agent for non-technical people. Its source is public under the MIT licence, it runs on the user's computer, it's free with your own key, and it sells a $12/month Pro tier. Can it let a user run zWork's agent on the user's own consumer plan (ChatGPT Go/Plus/Pro, Claude Pro/Max) instead of zWork's router? Three routes, judged separately for each provider:

- **(a) Official CLI as the engine.** zWork drives the user's installed official tool: Claude Code (`claude -p --output-format stream-json`) or the Claude Agent SDK on the user's plan login; Codex (`codex exec --json`, `codex app-server`, Codex SDK) on "Sign in with ChatGPT".
- **(b) An official sign-in that lends the plan to third-party apps.** Does one exist, is it generally available, who can use it.
- **(c) Token reuse.** zWork reads `~/.codex/auth.json` or Claude Code's keychain token, or runs its own OAuth with the CLI's client ID, and calls the backend directly.

"Personal use" below means a person wiring their own tools together for themselves. "Product" means zWork offering the route to its customers. zWork is always the second.

## TL;DR

| Route | Anthropic (Claude Pro/Max) | OpenAI (ChatGPT plans) |
|---|---|---|
| (a) Official CLI as engine | **Grey, leaning no.** Shipping unmodified Claude Code that the user signs into is allowed under the Commercial Terms. Using `claude -p` or the Agent SDK as zWork's hidden engine on a Pro/Max login is what the Agent SDK page forbids "unless previously approved". | **Not allowed** for a product that sells a paid tier. The app-server docs say its auth was never permitted for commercial or hosted services. The sanctioned variant is app-server fed a Sign in with ChatGPT token (route b). |
| (b) Official sign-in that lends the plan | **Doesn't exist for consumer plans.** Claude Platform OAuth with Linked billing (beta) only bills Console organisations that pay for API usage. Subscription-only organisations can't link. | **Exists, and zWork sits on the line.** Plan usage is self-serve for open-source, locally run apps. OpenAI sends "paid or remotely hosted" apps to an interest form. zWork is both open source and partly paid. Either way, users must be able to use their plan without paying zWork. |
| (c) Reuse the CLI's token, call the backend | **Not allowed.** Explicitly banned, and Anthropic says it may enforce without notice. | **Not allowed.** Banned by the Terms of Use, the SIWC terms (tokens only through the supported flow, no impersonating another app) and the app-server note. |

So the only candidate is **OpenAI (b)**, free inside zWork. It's built, and switched off until OpenAI confirms that an open-source app with a paid tier may use it. Nothing permitted exists today for Claude Pro/Max short of Anthropic's written approval.

## What zWork's "Your Claude Code sign-in" model does today

It is not a subscription route. `resolve_claude_code` (`sidecar-rust/src/server.rs`) reads `ANTHROPIC_AUTH_TOKEN` or `ANTHROPIC_API_KEY`, plus `ANTHROPIC_BASE_URL`, from the `env` block of `~/.claude/settings.json`. That is an API key or a gateway token the user put there. It never touches the Claude Code login. The label misleads when the endpoint isn't Anthropic's. A plan token (`sk-ant-oat…`) placed in those variables would be route (c), so the sidecar now ignores it.

## Anthropic

### What the primary sources say

- **Claude Code "Legal and compliance"** ([code.claude.com/docs/en/legal-and-compliance](https://code.claude.com/docs/en/legal-and-compliance)). This page has three relevant parts.
  - *Authentication and credential use.* Plan OAuth is for subscribers and for "ordinary use of Claude Code and other native Anthropic applications". Developers building products, including on the Agent SDK, should use an API key from the Console or a cloud provider. Developers may not collect, store or intermediate Claude.ai credentials or session tokens, and sign-in must finish in Anthropic's own flow. The page says Anthropic "does not permit third-party developers to offer Claude.ai login" or route requests through Free/Pro/Max/Ultra credentials for their users. Anthropic may enforce this without prior notice.
  - *Can customers offer Claude Code in their products?* This section is the opening for route (a). It allows preinstalling or running Claude Code in your product if you agree to the [Commercial Terms](https://www.anthropic.com/legal/commercial-terms) and meet two conditions:
    - the binary is unmodified and no built-in sign-in method is removed;
    - you don't pay for, resell or intermediate usage. Each end user signs in with their own API key, subscription credentials or cloud credential.

    The page adds that the credential rules do not stop an end user from signing in to the unmodified Claude Code binary with their own subscription, including where a platform hosts Claude Code.
  - *Acceptable use.* Advertised Pro/Max/Ultra limits assume "ordinary, individual usage of Claude Code and the Agent SDK".
- **Agent SDK overview** ([code.claude.com/docs/en/agent-sdk/overview](https://code.claude.com/docs/en/agent-sdk/overview)).
  - Rule: "Unless previously approved, Anthropic does not allow third party developers to offer claude.ai login" or rate limits for their products, including agents built on the Agent SDK. Use API keys instead.
  - The same page presents `claude -p --output-format json` as the way to drive the SDK's agent loop from other languages. So `claude -p` used as an engine is the Agent SDK in function.
  - The SDK is governed by the Commercial Terms when it powers products for your customers.
- **Consumer Terms** ([anthropic.com/legal/consumer-terms](https://www.anthropic.com/legal/consumer-terms), effective 2025-10-08):
  - no automated or non-human access unless through an API key or where Anthropic explicitly permits it;
  - users may not share their login or credentials, or make their account available to anyone else.
- **Help centre, "Use the Claude Agent SDK with your Claude plan"** ([support.claude.com/en/articles/15036540](https://support.claude.com/en/articles/15036540-use-the-claude-agent-sdk-with-your-claude-plan), page dated 2026-10-30). Plan limits: signed-in `claude -p` and Agent SDK usage counts against the user's subscription limits.
  - 2026-06-15 update: the previously announced change, which would have moved SDK usage to a separate monthly credit, is paused. SDK, `claude -p` and third-party app usage still draw on subscription limits.
  - 2026-10-07 update: confirms this still holds.
  - The page does not say whether a third-party product may do this.
- **Help centre, "Monthly API credits for Max, Ultra, and Team plans"** ([support.claude.com/en/articles/17154008](https://support.claude.com/en/articles/17154008-monthly-api-credits-for-max-ultra-and-team-plans)).
  - Max gets $100/month and Ultra $200/month of API credit, through a linked Console organisation.
  - The credit covers `claude -p`/SDK only when the user runs them themselves with that organisation's API key.
  - It does not cover "third-party apps billed through linked billing", and it is never used while signed in with the plan.
- **Claude Platform OAuth and Linked billing** (beta, beta header `user-profiles-billing-2026-10-01`; [overview](https://platform.claude.com/docs/en/manage-claude/oauth-apps/overview), [linked billing](https://platform.claude.com/docs/en/manage-claude/oauth-apps/linked-billing)).
  - A customer's Admin or Billing user approves an app at `auth.claude.com`.
  - The app then bills that organisation's API usage at the organisation's rates.
  - Organisations with only a Claude subscription can't link. Max/Ultra monthly API credits can't pay for these requests.
  - This is the only Anthropic "sign in" for third parties, and it is API billing, not plan usage.
- **Not verified from primary sources.** Thariq Shihipar's Jan/Feb 2026 posts about third-party harnesses and personal `claude -p` use, and Boris Cherny's April 2026 post moving third-party harness usage onto extra usage, are reported by [The Register (2026-02-20)](https://www.theregister.com/2026/02/20/anthropic_clarifies_ban_third_party_claude_access) and [TechCrunch (2026-04-04)](https://techcrunch.com/2026/04/04/anthropic-says-claude-code-subscribers-will-need-to-pay-extra-for-openclaw-support/). I did not fetch the original X posts. How the April change sits with the June help-centre note (third-party app usage still on subscription limits) is unclear.

### Verdicts

- **(a) Grey, leaning no for zWork.**
  - *Personal use.* A user running their own Claude Code, or `claude -p` in their own scripts, on their own plan is ordinary individual use. It counts against their plan limits.
  - *Product.* Two of Anthropic's own pages pull in different directions.
    - The legal page allows a product to run **unmodified Claude Code** that the end user signs into through Claude Code's own `/login`, if the vendor accepts the Commercial Terms and never touches the tokens.
    - The Agent SDK page forbids offering claude.ai login or rate limits for products built on the SDK without prior approval. Driving `claude -p` headless as zWork's agent engine, with zWork's prompt and tools, is the SDK use case.
  - A desktop app shelling out to the user's own install sits between the two. Nothing says outright that it's allowed, and the plan's limits are sized for "ordinary, individual" use. Treat it as needing Anthropic's written approval ("unless previously approved"; ask via [sales](https://www.anthropic.com/contact-sales)).
  - Practical requirements if approved:
    - the user installs and signs in to Claude Code themselves;
    - zWork never reads or stores the credential;
    - usage draws on the user's Pro/Max limits.
- **(b) Doesn't exist for consumer plans.** There is no "Sign in with Claude" that lends Pro/Max usage. Linked billing exists (beta) but bills API organisations. That doesn't fit zWork's non-technical audience, though it could fit business customers who already pay for the API.
- **(c) Not allowed.** Reading Claude Code's keychain token, reusing its OAuth client, or calling `api.anthropic.com` with a plan bearer token is exactly what the legal page bans: collecting or intermediating session tokens and routing requests through plan credentials. Enforcement has been server-side since early 2026 (secondary reports, unverified).

## OpenAI

### What the primary sources say

- **Codex app-server docs** ([developers.openai.com/codex/app-server](https://developers.openai.com/codex/app-server), now served at learn.chatgpt.com/docs/app-server), section "Auth endpoints":
  - Local or open-source apps built on app-server auth may keep using it, though OpenAI recommends moving to Sign in with ChatGPT.
  - "App-server authentication has never been permitted for commercial or hosted services."
  - Sign in with ChatGPT was launched for those cases; there is a partner waitlist.
  - Auth modes:
    - `chatgpt` / `chatgptDeviceCode`: Codex owns the login;
    - `apiKey`;
    - experimental `chatgptAuthTokens`, for host apps that already own the user's ChatGPT auth lifecycle.
  - `account/rateLimits/read` reports the plan's limits.
  - `dynamicTools` on `thread/start` is documented only as an experimental API (needs `capabilities.experimentalApi`). Nothing ties it to who may use ChatGPT sign-in.
- **Codex SDK** and **Non-interactive mode** ([codex-sdk](https://learn.chatgpt.com/docs/codex-sdk), [non-interactive-mode](https://learn.chatgpt.com/docs/non-interactive-mode)).
  - Both point to app-server for custom clients that handle auth.
  - API keys are the recommended default for automation. ChatGPT-managed auth in CI is "advanced", for trusted runners.
  - Neither page grants third-party products use of a user's ChatGPT login.
- **Codex Authentication** ([learn.chatgpt.com/docs/auth](https://learn.chatgpt.com/docs/auth)). Credentials are cached in `~/.codex/auth.json` or the OS keyring. The page says to treat `auth.json` like a password and not to share it. Copying it is described only for moving your own login to your own headless machine.
- **Sign in with ChatGPT (SIWC) developer docs** ([developers.openai.com/siwc](https://developers.openai.com/siwc); full text at [llms-full.txt](https://developers.openai.com/siwc/llms-full.txt)).
  - Access: SIWC is in a limited trial for selected commercial partners, through the [interest form](https://openai.com/form/sign-in-with-chatgpt-interest/) or an OpenAI rep. Plan usage is available to all open-source partners and selected private clients. Paid or remotely hosted apps are sent to the interest form.
  - [Request a client ID](https://developers.openai.com/siwc/request-client-id): register the OAuth app in the Platform org, submit it for review, then publish.
  - Plan-usage clients register their own client (`dynamic_agent_client`), use PKCE with a loopback callback, and keep tokens in the app's own path. Access tokens last 1 h and refresh tokens 30 days.
  - Inference goes to `https://api.openai.com/v1/responses` with `stream: true` and `store: false`.
  - [Codex app-server with SIWC](https://developers.openai.com/siwc/token-sharing-open-source/codex-app-server): the app runs `codex app-server` as a child process and passes the SIWC access token in `ACCESS_TOKEN`. No separate Codex sign-in is needed. `clientInfo` gives attribution.
  - Preview limitations:
    - no system-role messages; use `instructions`;
    - no `previous_response_id` over HTTP, `max_output_tokens`, `temperature`, `metadata` or `user`;
    - function tools go in namespaces or `additional_tools` input items;
    - no hosted tools: computer use, file search, code interpreter, hosted MCP, `tool_search`;
    - no audio or video input, Files upload API or transcription.
  - A 429 `subscription_sharing_usage_limit_exceeded` pauses plan-backed requests.
  - Limits: Plus has a 5-hour limit shared across all apps using the plan; the docs say it does not apply to Pro.
- **Sign in with ChatGPT Terms** ([openai.com/policies/sign-in-with-chatgpt-terms](https://openai.com/policies/sign-in-with-chatgpt-terms/), effective 2026-11-04).
  - §1, identity and tokens:
    - the app uses its own name and must not impersonate OpenAI or another app;
    - tokens are obtained only through the supported flow;
    - stored tokens stay local and under the user's control.
  - §3.1, plan usage:
    - no pooling, reselling or sharing usage or tokens, and no serving one user from another's plan;
    - requests come from the user's own runtime and their activity, with express consent before background use;
    - the plan is used only for the connected app, not as general API access;
    - users must be able to use their plan "without paying you or upgrading to a paid version of your application".
  - §7: OpenAI may monitor and suspend.
  - The terms don't require open source and don't ban paid apps as such.
- **Help centre** ([using your ChatGPT plan in other apps](https://help.openai.com/en/articles/20001542-using-your-chatgpt-plan-in-other-apps-and-sites); [Sign in with ChatGPT](https://help.openai.com/en/articles/20001410-sign-in-with-chatgpt); both "updated 5 days ago" with no exact date).
  - Plan usage in commercial apps needs Go, Plus, Pro or Business. Open-source tools stay available to all users.
  - Usage draws on the user's ChatGPT Work and Codex allowance. Users set a weekly per-app cap as a share of the total (10–100% per the dev docs), and can allow credits after the limit (off by default).
  - Identity partners listed: Airtable, GitLab, HubSpot, Notion, Supabase, Vercel.
- **Terms of Use** ([openai.com/policies/row-terms-of-use](https://openai.com/policies/row-terms-of-use/), effective 2026-01-01). "You may not share your account credentials" or make the account available to others. No circumventing rate limits.
- **Developer forum** ([thread, 2026-12-02/03](https://community.openai.com/t/sign-in-with-chatgpt-are-free-closed-source-local-apps-eligible/1423994)). A developer asked whether a free, closed-source local app is eligible.
  - The "OpenAI_Support" reply confirmed the §3.1 no-charge rule.
  - Eligibility for closed-source apps and the effect of later monetisation were left pending.
  - Staff status of that account isn't shown on the page.
- **OpenCode as evidence.** A search snippet of an OpenAI staff post on the developer forum lists OpenCode, Pi, Amp and Devin as partners supporting SIWC. I did not open the post itself. The Jan 2026 Codex-team posts about supporting ChatGPT plans in OpenCode were not fetched (X): **unverified**. Read together with the app-server note, OpenCode's legitimacy comes from being open source and, now, a SIWC partner. zWork is open source too, but unlike OpenCode's core it sells a paid tier of its own, so the comparison only goes so far.

### Verdicts

- **(a) Not allowed for zWork.**
  - Driving `codex app-server` with its own login (`account/login/start` with `chatgpt` or `chatgptDeviceCode`), or `codex exec` / the Codex SDK on the user's ChatGPT login, is "app-server authentication". OpenAI says that was never permitted for commercial services.
  - The docs don't separately name `codex exec` or the SDK. They wrap the same CLI and login, and nothing permits them for products.
  - Using experimental `dynamicTools` changes nothing about permission. It only adds API-instability risk.
  - *Personal use* (a user scripting their own Codex) is fine and counts against their plan.
  - The sanctioned form of this route is app-server fed a **SIWC** token via `ACCESS_TOKEN`, which is route (b).
- **(b) Exists. Plan usage must be free inside zWork, and zWork's eligibility needs OpenAI's word.**
  - In favour: plan usage is "available to all open-source partners", and the dynamic-registration flow needs no approval or client secret. zWork is MIT-licensed, public and runs locally.
  - Against: the same docs say to use the interest form to offer it "in a paid or remotely hosted app", and zWork sells a Pro tier.
  - The binding SIWC terms don't require open source and don't ban paid apps. They require that plan usage costs nothing extra in the app.
  - Plans: Go/Plus/Pro/Business. Usage counts against the user's plan, with per-app caps and the Plus 5-hour limit.
  - The no-charge rule means zWork can't make "use your ChatGPT plan" a $12 feature. It has to work on a free tier.
- **(c) Not allowed.** Reading `~/.codex/auth.json`, reusing Codex's client ID, or calling `chatgpt.com/backend-api/codex/responses` breaks the Terms of Use, which ban sharing credentials. It also breaks SIWC §1 (supported flow only, no impersonation) and the app-server note.

## What zWork should build

1. **ChatGPT: build it, ship it switched off.**
   - zWork's own agent loop calls `/v1/responses` with the user's token (no Codex dependency), so its tools, prompt and approvals stay the same.
   - Sign-in is the documented dynamic registration with PKCE and a loopback callback, under the name "zWork". Tokens stay in a `0600` file on the user's computer, which is what the docs describe and what zWork already does for API keys (`sidecar-rust/src/secretstore.rs` explains why there's no keychain).
   - Free in zWork. These turns go straight to OpenAI, so zWork's router never sees or counts them.
   - Ask for consent before background use (§3.1). Scheduled tasks must not run on the plan without it.
   - Before turning it on: send the [interest form](https://openai.com/form/sign-in-with-chatgpt-interest/) and say plainly that zWork is MIT-licensed, local, free with your own key and also sells Pro. Pricing pages must then list "Use your ChatGPT plan" as a free-plan feature.
2. **Claude: don't ship Pro/Max.** Keep the API key path. If Pro/Max support matters, ask Anthropic [sales](https://www.anthropic.com/contact-sales) for written approval for "a desktop app runs the user's own unmodified Claude Code, which the user signs into via `/login`; we never touch tokens".
3. **Never** read `~/.codex/auth.json` or the Claude Code keychain item, and never reuse either CLI's OAuth client ID.

## Open questions

- Whether an **open-source, locally run app that also sells a paid tier** may use the self-serve flow, or must wait for approval. This decides whether the switch gets turned on.
- Whether a free tier with paid add-ons satisfies SIWC §3.1, or whether any paid feature built on plan usage counts as "upgrading".
- Whether Anthropic's "offer Claude Code in products" allowance covers headless `claude -p` driven with a vendor's system prompt and MCP tools, or only interactive Claude Code. The two pages conflict, so it needs Anthropic's written answer.
- The status of Anthropic's April 2026 rule moving third-party harness usage onto extra usage, and the Thariq Shihipar statements. Both come from secondary reports and were not checked against the original posts.
- One developer reported in a GitHub PR, not checked here, that SIWC plan usage is refused for ChatGPT Business while Codex's own login works.
