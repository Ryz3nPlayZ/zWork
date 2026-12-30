import { useCallback, useEffect, useLayoutEffect, useRef, useState, type ReactNode } from "react";

/** How many messages a chat opens with, and how many more join while scrolling up. */
const PAGE = 30;

/** The box that scrolls these messages. */
function scrollerOf(el: HTMLElement | null) {
  let box = el?.parentElement ?? null;
  while (box && getComputedStyle(box).overflowY !== "auto") box = box.parentElement;
  return box;
}

/** Draws the newest messages first and earlier ones as you scroll up: drawing
 *  hundreds at once froze a slow computer for seconds. Key it by chat.
 *  shortcut: messages stay drawn once shown; drop far-away ones if scrolling through years of chat gets slow. */
export function NewestFirst({ count, children }: { count: number; children: (index: number) => ReactNode }) {
  const [first, setFirst] = useState<number | null>(null);
  const newest = Math.max(0, count - PAGE);
  // The chat may still be loading, so the first page is chosen when it arrives.
  if (first === null && count > 0) setFirst(newest);
  // Starting over from an earlier message makes the chat shorter than where we were.
  const from = Math.min(first ?? newest, newest);

  const top = useRef<HTMLButtonElement>(null);
  const before = useRef<{ height: number; at: number } | null>(null);
  const showEarlier = useCallback(() => {
    const scroller = scrollerOf(top.current);
    if (!scroller) return;
    before.current = { height: scroller.scrollHeight, at: scroller.scrollTop };
    setFirst(Math.max(0, from - PAGE));
  }, [from]);

  // Keep what you were reading in place. (Safari doesn't do this by itself.)
  const list = useRef<HTMLSpanElement>(null);
  useLayoutEffect(() => {
    const scroller = before.current && scrollerOf(list.current);
    if (scroller && before.current) scroller.scrollTop = before.current.at + scroller.scrollHeight - before.current.height;
    before.current = null;
  }, [from]);

  useEffect(() => {
    const button = top.current;
    if (!button) return;
    const seen = new IntersectionObserver(([entry]) => entry.isIntersecting && showEarlier(), {
      root: scrollerOf(button),
      rootMargin: "600px 0px 0px",
    });
    seen.observe(button);
    return () => seen.disconnect();
  }, [showEarlier]);

  return (
    <>
      <span ref={list} hidden />
      {from > 0 && (
        <button
          ref={top}
          type="button"
          onClick={showEarlier}
          className="press ring-focus self-center rounded-md px-2 py-1 text-[12.5px] text-ink-muted hover:bg-state-hover hover:text-ink"
        >
          Show earlier messages
        </button>
      )}
      {Array.from({ length: count - from }, (_, i) => children(from + i))}
    </>
  );
}
