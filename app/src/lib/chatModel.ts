import type { ProvidersResponse } from "./api";

/**
 * Hosted tiers: how much of the allowance a message uses next to zWork's
 * everyday model (from typical-task cost at floor prices), and the plan that
 * unlocks it. zWork routes each task itself, so its cost varies; free users
 * get a few tasks a month on the stronger model.
 */
export const HOSTED_TIERS: Record<string, { multiplier: string; plan: 0 | 1 | 2 }> = {
  "zwork-auto": { multiplier: "", plan: 0 },
  "zwork-free": { multiplier: "", plan: 0 },
  "zwork-apex": { multiplier: "30×", plan: 1 },
};
export const PLAN_RANK = { free: 0, pro: 1, max: 2 } as const;

/** Keeps `current` if it can be used, else the default model, else any that works. */
export function pickAvailableModel(providers: ProvidersResponse | null, current = "") {
  if (!providers) return current;
  const configured = providers.models.filter((m) => m.configured).map((m) => m.id);
  return [current, providers.default_model].find((id) => id && configured.includes(id)) || configured[0] || providers.models[0]?.id || "";
}

/** The model an opened chat goes on with: the one last used in it, while it's
 *  still connected and in the person's plan. Otherwise the one new chats use. */
export function modelForChat(
  own: string | undefined,
  forNewChats: string,
  providers: ProvidersResponse | null,
  tier?: keyof typeof PLAN_RANK,
) {
  const locked = !!own && !!tier && (HOSTED_TIERS[own]?.plan ?? 0) > PLAN_RANK[tier];
  const usable = !!own && !locked && (!providers || providers.models.some((m) => m.id === own && m.configured));
  return usable ? own : pickAvailableModel(providers, forNewChats);
}
