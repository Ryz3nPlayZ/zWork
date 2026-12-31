// "Ask before changes" is the setting everyone starts with. The check behind it
// read single commands only, so a loop, a small script or a variable could
// delete a folder of someone's files without a question. Real files here, in a
// folder outside zWork's own: a no leaves them, a yes lets the step run.
import { existsSync, mkdtempSync, readdirSync, rmSync, writeFileSync } from "node:fs";
import { homedir } from "node:os";
import { basename, join } from "node:path";
import AxeBuilder from "@axe-core/playwright";
import { expect, test } from "./test";
import { expectInsideViewport, openApp, send, shot, waitForTurnEnd } from "./helpers";

const run = (command: string) => `Tidy up my photos [e2e:run ${Buffer.from(command).toString("base64")}]`;

let folder = "";
test.beforeEach(() => {
  folder = mkdtempSync(join(homedir(), "zwork-e2e-photos-"));
  for (const name of ["beach.png", "cat.png", "wedding.png"]) writeFileSync(join(folder, name), "a photo");
});
test.afterEach(() => rmSync(folder, { recursive: true, force: true }));

const ways = {
  "a loop": (dir: string) => `for f in ${dir}/*.png; do rm "$f"; done`,
  "a small script": (dir: string) =>
    `python3 - <<'EOF'\nimport os\nfolder = "${dir}"\nfor name in os.listdir(folder):\n    os.remove(os.path.join(folder, name))\nEOF`,
  "a variable": (dir: string) => `DIR="${dir}"\nrm -f "$DIR"/*.png`,
};

for (const [way, command] of Object.entries(ways)) {
  test(`deleting my files with ${way} asks first, and a no keeps them`, async ({ page }, testInfo) => {
    await openApp(page);
    await send(page, run(command(folder)));
    await expect(page.getByText("zWork needs your OK")).toBeVisible();
    await expect(page.getByText(/^Delete or move /)).toContainText(way === "a small script" ? basename(folder) : "files in your");
    await expect(page.getByText(/bash/), "no names of tools").toHaveCount(0);
    expect(readdirSync(folder), "nothing happens before the answer").toHaveLength(3);
    await shot(page, testInfo, `ask-${way.replaceAll(" ", "-")}`);

    await page.getByRole("button", { name: "Don't allow" }).click();
    await waitForTurnEnd(page);
    await expect(page.getByRole("main").getByText("I left everything as it was.")).toBeVisible();
    expect(readdirSync(folder)).toHaveLength(3);
  });
}

test("a yes covers that one step, not the next delete (dark, short window)", async ({ page }, testInfo) => {
  await page.setViewportSize({ width: 860, height: 560 });
  await openApp(page, { dark: true });
  await send(page, run(`rm -rf ${folder}/cat.png`));
  const allow = page.getByRole("button", { name: "Allow", exact: true });
  await expect(allow).toBeVisible();
  await expect(page.getByText(/cat\.png/).last()).toBeVisible();
  await expectInsideViewport(page, allow, "the Allow button");
  await shot(page, testInfo, "ask-dark-short");
  const { violations } = await new AxeBuilder({ page }).include("main").withRules(["color-contrast"]).analyze();
  expect(violations.flatMap((v) => v.nodes.map((n) => n.html))).toEqual([]);
  await allow.click();
  await waitForTurnEnd(page);
  expect(readdirSync(folder)).toEqual(["beach.png", "wedding.png"]);

  await send(page, run(`rm -rf ${folder}`));
  await expect(allow).toBeVisible();
  expect(existsSync(folder)).toBe(true);
  await page.getByRole("button", { name: "Don't allow" }).click();
  await waitForTurnEnd(page);
  expect(readdirSync(folder)).toHaveLength(2);
});

test("reading my files and working in zWork's own folder needs no question", async ({ page }) => {
  await openApp(page);
  const work = `scratch/e2e-${basename(folder)}`;
  await send(page, run(`mkdir -p ${work} && cp ${folder}/*.png ${work}/ && for f in ${work}/*.png; do rm "$f"; done; rmdir ${work}; ls ${folder}`));
  await waitForTurnEnd(page);
  await expect(page.getByRole("main").getByText("All tidied up.")).toBeVisible();
  await expect(page.getByText("zWork needs your OK")).toHaveCount(0);
  expect(readdirSync(folder)).toHaveLength(3);
});
