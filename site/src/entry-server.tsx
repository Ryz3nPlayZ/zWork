import { renderToString } from "react-dom/server";
import App from "./App";
import { setServerPath } from "./lib/router";

export { PAGES, ORIGIN } from "./lib/seo";
export { FAQ, TIERS } from "./sections/Closing";
export { GUIDES } from "./lib/guides";

/** Renders one route to HTML at build time, so crawlers that don't run JavaScript still read the page. */
export function render(path: string) {
  setServerPath(path);
  return renderToString(<App />);
}
