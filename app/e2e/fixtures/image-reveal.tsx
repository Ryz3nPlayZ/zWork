// The real ImageCard on its own page, for e2e/image-reveal.e2e.ts: it churns
// until window.finishImage() is called, then reveals /api/files/output-image
// (the test serves that). Needs no backend, so it also runs on Windows in CI.
import "../../src/index.css";
import { useState } from "react";
import { createRoot } from "react-dom/client";
import { ImageCard } from "../../src/components/ImageCard";

function Harness() {
  const [done, setDone] = useState(false);
  (window as unknown as { finishImage: () => void }).finishImage = () => setDone(true);
  return (
    // ?small: a narrow card, so machines that draw WebGL on the CPU keep up.
    <div className="p-6" style={location.search.includes("small") ? { width: 200 } : undefined}>
      <ImageCard
        part={{
          kind: "tool",
          id: "img-1",
          tool: "generate_image",
          label: "Image",
          input: { prompt: "A teal square", aspect: "1:1" },
          done,
          ok: done || undefined,
          result: done ? JSON.stringify({ path: "/outputs/teal.png" }) : undefined,
        }}
      />
    </div>
  );
}

// ?empty: no card, for tests that only need a page.
if (!location.search.includes("empty")) createRoot(document.getElementById("root")!).render(<Harness />);
