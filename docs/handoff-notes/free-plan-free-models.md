---
name: free-plan-free-models
description: "Owner said yes (2026-12-08) to free plan on free models; code is commit 2019177 on claude/zen-taussig-01eb25, not merged or deployed; tracked in Linear THE-147"
metadata:
  node_type: memory
  type: project
  modified: 2026-12-09T03:20:06.586Z
---

On 2026-12-08 the owner decided the free plan should run on free models, ending the hold set on 2026-11-28.

The code already exists in commit `2019177` on branch `claude/zen-taussig-01eb25`, in `cloud-src/api`. It sends free runs to OpenRouter's free models (Particle, then ERNIE), falls back to paid Flash, and can be turned off with `ROUTER_FREE_MODELS=0`. The same commit has a hidden NVIDIA test tier, which can stay off. The work is tracked in Linear THE-147.

**Why:** cost. Free users shouldn't burn paid tokens.

**How to apply:** rebase the commit onto main, and confirm the models are still free and handle tool calls. Deploying still needs the owner's yes at deploy time; see [[prod-vm-deploy-procedure]] and [[auto-router-rollout]].
