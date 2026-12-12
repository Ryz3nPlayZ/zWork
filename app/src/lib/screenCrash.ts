/** What the ErrorBoundary sends when the screen crashes: the error's own
 *  message and the name of the nearest component. The local backend scrubs
 *  and throttles it before anything leaves the computer (error_reports.rs). */
export interface ScreenCrash {
  message: string;
  component: string;
}

/** First component name in a React component stack. Chrome-style stacks
 *  read "at ChatView (http://...)", older ones "in ChatView". */
export function firstComponent(stack: string | null | undefined): string {
  const m = /(?:^|\n)\s*(?:at|in)\s+([A-Za-z_$][\w$]*)/.exec(stack ?? "");
  return m ? m[1].slice(0, 60) : "";
}

export function screenCrash(error: unknown, componentStack: string | null | undefined): ScreenCrash {
  const err = error instanceof Error ? error : new Error(String(error));
  const message = `${err.name}: ${err.message}`.slice(0, 1000);
  return { message, component: firstComponent(componentStack) };
}
