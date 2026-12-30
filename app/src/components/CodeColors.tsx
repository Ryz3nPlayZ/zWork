// Its own file so its 300 languages load with the first code block, not when zWork starts.
import { Prism } from "react-syntax-highlighter";
import { oneDark, oneLight } from "react-syntax-highlighter/dist/esm/styles/prism";
import { useResolvedTheme } from "../lib/theme";

/** `style` is shared with the plain text shown while this loads, so nothing moves. */
export default function CodeColors({ code, language, style }: { code: string; language: string; style: React.CSSProperties }) {
  // Follows the live color scheme, so code blocks flip with dark mode.
  const theme = useResolvedTheme();
  return (
    <Prism
      language={language || "text"}
      style={(theme === "dark" ? oneDark : oneLight) as Record<string, React.CSSProperties>}
      customStyle={style}
      codeTagProps={{ style: { fontFamily: style.fontFamily } }}
    >
      {code}
    </Prism>
  );
}
