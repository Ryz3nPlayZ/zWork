---
name: auto-router-rollout
description: "Hosted lineup became zwork-auto + zwork-apex (b786ec0..66fce0a, 2026-10-11); gateway DEPLOYED 2026-10-17, desktop v0.6.0 tagged same day; classifier verdicts still unverified (no traffic yet)"
metadata:
  node_type: memory
  type: project
  modified: 2026-10-11T22:48:26.334Z
---

On 2026-10-11 the hosted tiers (flash/pro/ultra/apex) were replaced by `zwork-auto` (gateway-side router: DS flash → Gemini for images → MiMo v2.6 Pro on classifier/struggle, 5% paid A/B to luna/glm-flash) and `zwork-apex` (Sol, Pro+Max). Free users get 3 escalated runs/30d. Design is documented in docs/CLOUD.md "Hosted lineup and the auto router".

**Why:** user wanted a black-box router that keeps cost on cheap models except for genuinely hard tasks.

**How to apply:** the gateway was deployed on 2026-10-17 (image c1191f561cf4; rollback tag `cloud-axum_api:rollback-20261017` is the 0ce2196 build). The prod env still lacks FREE_ESCALATIONS_30D/ROUTER_AB_PERCENT/ROUTER_ESCALATE_AFTER_CALLS, so the defaults are in use (3/5/40). Desktop v0.6.0 was tagged on 2026-10-17. At deploy time there had been no traffic since 10-16, so next session check `routing_decision` on recent `gateway_requests` rows (the old rows hold `provider_order` and have no route/why): if the classifier never returns HARD, `reasoning: {enabled:false}` + max_tokens 16 may be eating the reply on DS v4.1 flash.

**2026-10-21 (d74d15c + f5cf2cb, pushed, NOT deployed):** the user asked to prioritize GLM 5.3 Flash and DeepSeek V4.1 Flash 1017, so the flash route is now [glm-5.3-flash, deepseek-v4.1-flash-1017, luna] (1017 is ~6x the old DS input price); the classifier still uses the old DEEPSEEK_FLASH. The gateway also drops reasoning-off for Sol (fixes 'Reasoning is mandatory' on summaries). Both go live only on the next gateway deploy.

The apex display name is literally the string "??????" everywhere (store.ts, site, docs). The user typed it that way in their request; ask whether that's intended.
