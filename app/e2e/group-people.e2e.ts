// Group chat with other zWork users (THE-211). The backend talks to the fake relay in fake-rooms.mjs, the way
// it talks to zWork Cloud. You are Sam (token "e2e-sam"); the test plays Kim by calling the relay with "e2e-kim".
// Covered: invite people from a crew group, Kim joins and writes, it shows with her name and initials, your reply
// reaches her; joining someone else's group by pasting their link; a dead link; leaving; and the relay not being
// switched on yet (the cloud as it is today), which must say so plainly. Messages come down one open stream (push,
// not polling); none is open without a shared group, and a dropped connection catches up when it's back.
// Messages are end-to-end encrypted: the relay only ever gets sealed text, and the key (in the link's #k= part)
// never reaches it. Kim seals and opens hers here with the same cipher the app uses.
import { xchacha20poly1305 } from "@noble/ciphers/chacha.js";
import { createHash, createPublicKey, diffieHellman, generateKeyPairSync, randomBytes, type KeyObject } from "node:crypto";
import type { APIRequestContext, Page, TestInfo } from "@playwright/test";
import { expect, test } from "./test";
import { expectInsideViewport, openApp, removeCrew, send, shot as saveShot, waitForTurnEnd } from "./helpers";

async function shot(page: Page, testInfo: TestInfo, name: string) {
  await saveShot(page, testInfo, name);
  if (process.env.QA_SHOTS) await page.screenshot({ path: `${process.env.QA_SHOTS}/${name.replace(/[^\w-]+/g, "-")}.png` });
}

const port = Number(process.env.E2E_BACKEND_PORT || 8799);
const backend = `http://127.0.0.1:${port}`;
const relay = `http://127.0.0.1:${Number(process.env.E2E_CLOUD_PORT || port + 2)}`;
const headers = { "x-zwork-token": process.env.E2E_TOKEN || "e2e" };
const NAME = "Maxine Ops";

const as = (who: string) => ({ authorization: `Bearer e2e-${who}` });
const signIn = (request: APIRequestContext, token: string) => request.put(`${backend}/api/settings`, { headers, data: { api_keys: { zwork_router: token } } });
const relayOn = (request: APIRequestContext, on: boolean) => request.post(`${relay}/__e2e/rooms`, { data: { on, reset: true } });
type Stats = { open: number; opened: number; refused: number; fetches: Record<string, number>; received: string[] };
const stats = async (request: APIRequestContext) => (await (await request.get(`${relay}/__e2e/rooms`)).json()) as Stats;

async function kim<T>(request: APIRequestContext, method: "get" | "post", path: string, data?: object): Promise<T> {
  return person<T>(request, "kim", method, path, data);
}
async function person<T>(request: APIRequestContext, who: string, method: "get" | "post" | "delete", path: string, data?: object): Promise<T> {
  const res = await request[method](`${relay}/api/rooms${path}`, { headers: as(who), data });
  expect(res.ok(), `${who}: ${method} ${path}`).toBe(true);
  return (await res.json()) as T;
}
type Msg = { author_id: string; body: string };

// The app's sealed format: {"v":1,"n":<24-byte nonce>,"c":<ciphertext of {"body","crew"}>}, base64url.
const b64 = (b: Uint8Array) => Buffer.from(b).toString("base64url");
const newKey = () => b64(randomBytes(32));
const keyOf = (link: string) => link.split("#k=")[1] ?? "";
// A change to the group (joined, left, renamed, added, removed) rides inside as `event`; `body` holds plain words
// for apps that don't know events yet.
type GroupEvent = { kind: string; value: string; user?: string };
function seal(key: string, body: string, event?: GroupEvent) {
  const n = randomBytes(24);
  const c = xchacha20poly1305(Buffer.from(key, "base64url"), n).encrypt(Buffer.from(JSON.stringify({ body, crew: null, event })));
  return JSON.stringify({ v: 1, n: b64(n), c: b64(c) });
}
// After someone is removed or leaves, the group gets a new key. Each person's app has its own key pair for the
// group (X25519) and puts the public half, `pk`, in what it seals; the new group key goes out in a silent `rekey`
// message, sealed with the old group key, with the new one wrapped separately for each person still in.
type Person = { pk: string; secret: KeyObject };
function keyPair(): Person {
  const { publicKey, privateKey } = generateKeyPairSync("x25519");
  return { pk: publicKey.export({ format: "jwk" }).x as string, secret: privateKey };
}
type Grant = { e: number; to: Record<string, string> };
type Opened = { body: string; event?: GroupEvent; pk?: string; grant?: Grant };
function sealAt(key: string, epoch: number, inner: object) {
  const n = randomBytes(24);
  const c = xchacha20poly1305(Buffer.from(key, "base64url"), n).encrypt(Buffer.from(JSON.stringify({ crew: null, ...inner })));
  return JSON.stringify({ v: 1, ...(epoch ? { e: epoch } : {}), n: b64(n), c: b64(c) });
}
/** The group key wrapped for `me` by `from` (their pk), for room `roomId` at `epoch`. */
function unwrap(me: Person, fromPk: string, roomId: string, epoch: number, wrapped: string): string | null {
  const shared = diffieHellman({ privateKey: me.secret, publicKey: createPublicKey({ key: { kty: "OKP", crv: "X25519", x: fromPk }, format: "jwk" }) });
  const e = Buffer.alloc(4);
  e.writeUInt32LE(epoch);
  const pair = createHash("sha256").update(Buffer.concat([Buffer.from("zwork group key v1\0"), shared, Buffer.from(roomId), e])).digest();
  const [n, c] = wrapped.split(".");
  try {
    return b64(xchacha20poly1305(pair, Buffer.from(n, "base64url")).decrypt(Buffer.from(c, "base64url")));
  } catch {
    return null;
  }
}
function openSealed(key: string, sealed: string): Opened | null {
  try {
    const { n, c } = JSON.parse(sealed);
    return JSON.parse(Buffer.from(xchacha20poly1305(Buffer.from(key, "base64url"), Buffer.from(n, "base64url")).decrypt(Buffer.from(c, "base64url"))).toString());
  } catch {
    return null;
  }
}
const open = (key: string, sealed: string) => openSealed(key, sealed)?.body ?? null;
/** Someone else's app announcing a change to the group. */
const announce = (request: APIRequestContext, who: string, roomId: string, key: string, event: GroupEvent, body: string) =>
  person(request, who, "post", `/${roomId}/messages`, { client_id: `${who}-${event.kind}-${Date.now()}`, body: seal(key, body, event) });
/** Joins by link and says so, the way the app does. */
async function joins(request: APIRequestContext, who: string, link: string) {
  const { room } = await person<{ room: { id: string } }>(request, who, "post", "/join", { code: link.split("#")[0] });
  await announce(request, who, room.id, keyOf(link), { kind: "joined", value: "" }, "joined");
  return room.id;
}
/** The group changes the relay carried, opened with the key. */
const eventsSeen = async (request: APIRequestContext, roomId: string, key: string) =>
  (await kim<{ messages: Msg[] }>(request, "get", `/${roomId}/messages`)).messages.flatMap((m) => openSealed(key, m.body)?.event ?? []);
const kimSays = (request: APIRequestContext, roomId: string, key: string, body: string) =>
  kim(request, "post", `/${roomId}/messages`, { client_id: `kim-${Date.now()}`, body: seal(key, body) });
const kimReads = async (request: APIRequestContext, roomId: string, key: string) =>
  (await kim<{ messages: Msg[] }>(request, "get", `/${roomId}/messages`)).messages.map((m) => ({ ...m, text: open(key, m.body) }));
/** Nothing that reached the relay holds the key or any of these words in the clear. */
async function relaySawNoneOf(request: APIRequestContext, secrets: string[]) {
  const { received } = await stats(request);
  expect(received.length).toBeGreaterThan(0);
  for (const s of secrets) expect(received.filter((r) => r.includes(s)), s).toEqual([]);
}

async function removeGroupChats(request: APIRequestContext) {
  const { chats } = (await (await request.get(`${backend}/api/chats`, { headers })).json()) as { chats: { id: string }[] };
  for (const c of chats) await request.delete(`${backend}/api/chats/${c.id}`, { headers });
}

test.beforeEach(async ({ request }) => {
  await removeGroupChats(request);
  await removeCrew(request, [NAME]);
  await request.post(`${backend}/api/crew`, { headers, data: { name: NAME, color: "#d97757", instructions: "Maxine helps with ops." } });
  await relayOn(request, true);
  await signIn(request, "e2e-sam");
});
test.afterEach(async ({ request }) => {
  await removeGroupChats(request);
  await removeCrew(request, [NAME]);
  await relayOn(request, true);
  await signIn(request, "");
});

async function startGroup(page: Page) {
  await page.getByRole("button", { name: "Crew", exact: true }).click();
  await page.getByRole("button", { name: "New group chat" }).click();
  const dialog = page.getByRole("dialog", { name: "New group chat" });
  await dialog.getByRole("checkbox", { name: NAME }).check({ force: true });
  await dialog.getByRole("button", { name: "Start chat" }).click();
  await expect(page.getByTestId("group-empty")).toBeVisible();
}

const openMembers = async (page: Page) => {
  await page.getByRole("button", { name: /^Group members:/ }).click();
  return page.getByRole("dialog", { name: "Group members" });
};

for (const dark of [false, true]) {
  test(`invite people: Kim joins by link, her messages show with her name, yours reach her (${dark ? "dark" : "light"})`, async ({ page, request }, testInfo) => {
    test.setTimeout(90_000);
    await page.setViewportSize({ width: 1100, height: 760 });
    await openApp(page, { dark });
    await startGroup(page);
    // No shared group yet: no connection to the relay at all.
    await expect.poll(async () => (await stats(request)).open).toBe(0);

    let sheet = await openMembers(page);
    await expect(sheet.getByRole("heading", { name: "People" })).toBeVisible();
    await sheet.getByRole("button", { name: "Invite people" }).click();
    const link = await sheet.getByRole("textbox", { name: "Invite link" }).inputValue();
    expect(link).toMatch(/^https:\/\/tryzwork\.app\/join\/\w+#k=[\w-]{43}$/);
    const key = keyOf(link);
    await expect(sheet.getByText(/Anyone with this link can join for 7 days/)).toBeVisible();
    await expect(sheet.getByText(/end-to-end encrypted, so zWork can't read them\. Anyone with the invite link can/)).toBeVisible();
    await shot(page, testInfo, `invite ${dark ? "dark" : "light"}`);
    await sheet.getByRole("button", { name: "Done" }).click();

    // Kim joins with the link and writes. It arrives without a reload, under her name, with her initials.
    // Like the app, Kim sends the relay only the part before the #.
    const { room } = await kim<{ room: { id: string } }>(request, "post", "/join", { code: link.split("#")[0] });
    await kimSays(request, room.id, key, "Hi Sam, Kim here. Shall we plan the trip?");
    const thread = page.getByTestId("group-thread");
    await expect(thread.getByText("Hi Sam, Kim here. Shall we plan the trip?")).toBeVisible({ timeout: 20_000 });
    await expect(thread.getByText("Kim", { exact: true })).toBeVisible();
    await expect(thread.getByTestId("person-avatar").first()).toHaveText("K");
    // It was pushed down the one open stream; the app never polled for it.
    expect(await stats(request)).toMatchObject({ open: 1 });
    expect((await stats(request)).fetches["u-sam"] ?? 0).toBe(0);
    // Kim's message didn't @name Maxine, so Maxine stays quiet.
    await expect(page.getByRole("button", { name: "Stop", exact: true })).toHaveCount(0);
    // The header shows Kim beside the crew.
    await expect(page.getByRole("button", { name: /^Group members: Kim, Maxine Ops$/ })).toBeVisible();

    // You answer; it reaches Kim once, and only she can open it.
    await send(page, "Yes! Friday works for me.");
    await expect
      .poll(async () => (await kimReads(request, room.id, key)).filter((m) => m.text === "Yes! Friday works for me.").length, { timeout: 20_000 })
      .toBe(1);
    const mine = (await kimReads(request, room.id, key)).find((m) => m.text?.startsWith("Yes!"));
    expect(mine?.author_id).toBe("u-sam");
    expect(mine?.body).not.toContain("Friday");
    await relaySawNoneOf(request, [key, "Friday works", "plan the trip"]);
    await shot(page, testInfo, `thread with kim ${dark ? "dark" : "light"}`);

    // The members sheet lists Kim; leaving asks first, then the chat stays here but stops syncing.
    sheet = await openMembers(page);
    const people = sheet.getByRole("list", { name: "People in this group" });
    await expect(people.getByText("Kim")).toBeVisible();
    await expect(people.getByText(/\(you\)/)).toBeVisible();
    await shot(page, testInfo, `members with kim ${dark ? "dark" : "light"}`);
    await sheet.getByRole("button", { name: "Leave group" }).click();
    await page.getByRole("alertdialog", { name: "Leave this group?" }).or(page.getByRole("dialog", { name: "Leave this group?" })).getByRole("button", { name: "Leave group" }).click();
    await expect(sheet.getByRole("button", { name: "Invite people" })).toBeVisible();
    await expect
      .poll(async () => (await kim<{ room: { members: { user_id: string }[] } }>(request, "get", `/${room.id}`)).room.members.map((m) => m.user_id))
      .toEqual(["u-kim"]);
    // The last shared group is gone, and so is the connection.
    await expect.poll(async () => (await stats(request)).open).toBe(0);
  });
}

test("a dropped connection catches up when it's back, without polling", async ({ page, request }) => {
  test.setTimeout(90_000);
  // Kim starts a group; Sam joins it by link.
  const { room } = await kim<{ room: { id: string } }>(request, "post", "", { title: "Book club" });
  const { invite } = await kim<{ invite: { code: string } }>(request, "post", `/${room.id}/invites`);
  const key = newKey();
  await openApp(page);
  await page.getByRole("button", { name: "Crew", exact: true }).click();
  await page.getByRole("button", { name: "Join a group" }).click();
  const dialog = page.getByRole("dialog", { name: "Join a group chat" });
  await dialog.getByRole("textbox", { name: /Paste the invite link/ }).fill(`https://tryzwork.app/join/${invite.code}#k=${key}`);
  await dialog.getByRole("button", { name: "Join", exact: true }).click();
  await expect.poll(async () => (await stats(request)).open, { timeout: 20_000 }).toBe(1);

  // The connection drops and can't come back yet. The app catches up the slow way once, then waits.
  await request.post(`${relay}/__e2e/rooms`, { data: { streams: false } });
  await expect.poll(async () => (await stats(request)).refused, { timeout: 20_000 }).toBeGreaterThan(0);
  await expect.poll(async () => (await stats(request)).fetches["u-sam"] ?? 0, { timeout: 20_000 }).toBeGreaterThan(1);
  const fetched = (await stats(request)).fetches["u-sam"];

  // Kim writes while Sam is cut off; when the connection is back, the missed message is replayed down it.
  await kimSays(request, room.id, key, "Chapter three by Sunday?");
  await request.post(`${relay}/__e2e/rooms`, { data: { streams: true } });
  await expect(page.getByTestId("group-thread").getByText("Chapter three by Sunday?")).toBeVisible({ timeout: 45_000 });
  expect((await stats(request)).fetches["u-sam"]).toBe(fetched);
  expect((await stats(request)).open).toBe(1);
});

test("join a group by pasting a link, in a short dark window; a dead link, a link without its key and a message that won't open say so", async ({ page, request }, testInfo) => {
  test.setTimeout(90_000);
  await page.setViewportSize({ width: 1000, height: 560 });
  // Kim starts a group and sends Sam a link.
  const { room } = await kim<{ room: { id: string } }>(request, "post", "", { title: "Weekend trip" });
  const { invite } = await kim<{ invite: { code: string } }>(request, "post", `/${room.id}/invites`);
  const key = newKey();
  await kimSays(request, room.id, key, "Welcome! Bring snacks.");

  await openApp(page, { dark: true });
  await page.getByRole("button", { name: "Crew", exact: true }).click();
  await page.getByRole("button", { name: "Join a group" }).click();
  const dialog = page.getByRole("dialog", { name: "Join a group chat" });
  const box = dialog.getByRole("textbox", { name: /Paste the invite link/ });

  await box.fill(`https://tryzwork.app/join/nope#k=${key}`);
  await dialog.getByRole("button", { name: "Join", exact: true }).click();
  await expect(dialog.getByTestId("join-group-error")).toHaveText("That invite link has expired or was turned off. Ask for a new one.");
  await shot(page, testInfo, "join dead link short dark");

  // Cut off before the #: the app says what's missing and doesn't even ask the relay.
  await box.fill(`https://tryzwork.app/join/${invite.code}`);
  await dialog.getByRole("button", { name: "Join", exact: true }).click();
  await expect(dialog.getByTestId("join-group-error")).toHaveText(/missing its last part/);
  expect((await stats(request)).received.filter((r) => r.includes(invite.code))).toEqual([]);
  await shot(page, testInfo, "join link without key short dark");

  await box.fill(`https://tryzwork.app/join/${invite.code}#k=${key}`);
  await box.press("Enter");
  await expect(dialog).toHaveCount(0);
  const thread = page.getByTestId("group-thread");
  await expect(thread.getByText("Welcome! Bring snacks.")).toBeVisible({ timeout: 20_000 });
  await expect(page.getByRole("button", { name: /^Group members: Kim$/ })).toBeVisible();
  await expect(page.getByRole("button", { name: /Weekend trip/ }).first()).toBeVisible();
  await send(page, "Thanks Kim!");
  await expect
    .poll(async () => (await kimReads(request, room.id, key)).some((m) => m.text === "Thanks Kim!"), { timeout: 20_000 })
    .toBe(true);

  // A message sealed with another key says so in its place, and the thread carries on.
  await kimSays(request, room.id, newKey(), "not for you");
  await kimSays(request, room.id, key, "Did you get that?");
  await expect(thread.getByText("This message couldn't be opened.")).toBeVisible({ timeout: 20_000 });
  await expect(thread.getByText("Did you get that?")).toBeVisible();
  await relaySawNoneOf(request, [key, "Thanks Kim", "Bring snacks"]);
  await shot(page, testInfo, "joined short dark");
});

test("before the relay is switched on, inviting and joining say so plainly", async ({ page, request }, testInfo) => {
  await relayOn(request, false);
  await openApp(page);
  await startGroup(page);
  const sheet = await openMembers(page);
  await sheet.getByRole("button", { name: "Invite people" }).click();
  await expect(sheet.getByTestId("group-people-error")).toHaveText(
    "Group chats with other people aren't switched on yet. Your crew group chats work as usual.",
  );
  await shot(page, testInfo, "invite not switched on");
  await sheet.getByRole("button", { name: "Done" }).click();
  // The crew group still works.
  await send(page, "[e2e:who] @Maxine are you there");
  await expect(page.getByTestId("group-thread").getByText("Maxine Ops here.")).toBeVisible({ timeout: 30_000 });
  await waitForTurnEnd(page);

  await page.getByRole("button", { name: "Crew", exact: true }).click();
  await page.getByRole("button", { name: "Join a group" }).click();
  const dialog = page.getByRole("dialog", { name: "Join a group chat" });
  await dialog.getByRole("textbox").fill(`https://tryzwork.app/join/abc#k=${newKey()}`);
  await dialog.getByRole("button", { name: "Join", exact: true }).click();
  await expect(dialog.getByTestId("join-group-error")).toHaveText(/aren't switched on yet/);

  await shot(page, testInfo, "join not switched on");
});

for (const c of [
  { label: "light", dark: false, size: { width: 1100, height: 760 } },
  { label: "short dark window", dark: true, size: { width: 900, height: 560 } },
]) {
  test(`after it starts: Invite in the header, joins, leaves, renames and crew changes show as lines, the owner removes someone (${c.label})`, async ({ page, request }, testInfo) => {
    test.setTimeout(120_000);
    const tag = c.label.replace(/\s+/g, "-");
    await page.setViewportSize(c.size);
    await openApp(page, { dark: c.dark });
    await startGroup(page);

    // Inviting is one click from the header, any time: the group panel opens with a link ready.
    await page.getByRole("button", { name: "Invite", exact: true }).click();
    const sheet = page.getByRole("dialog", { name: "Group members" });
    const linkBox = sheet.getByRole("textbox", { name: "Invite link" });
    await expect(linkBox).toHaveValue(/#k=/);
    await expect(linkBox).toBeFocused();
    const link = await linkBox.inputValue();
    const key = keyOf(link);
    await expectInsideViewport(page, sheet, "group panel");
    await shot(page, testInfo, `panel invite ${tag}`);
    await sheet.getByRole("button", { name: "Done" }).click();

    // Four people join. Each shows as a line, and the header's faces and member list catch up without a reload.
    const thread = page.getByTestId("group-thread");
    const roomId = await joins(request, "kim", link);
    for (const who of ["lee", "ana", "bo"]) await joins(request, who, link);
    for (const who of ["Kim", "Lee", "Ana", "Bo"]) await expect(thread.getByTestId("group-note").filter({ hasText: `${who} joined` })).toHaveCount(1, { timeout: 20_000 });
    const header = page.getByRole("button", { name: /^Group members:/ });
    await expect(header).toHaveAccessibleName("Group members: Kim, Lee, Ana, Bo, Maxine Ops", { timeout: 20_000 });
    // Five members, four faces, no count badge.
    await expect(header.locator(":scope > span")).toHaveCount(4);
    await kimSays(request, roomId, key, "sure, connecting git");
    await expect(thread.getByText("sure, connecting git")).toBeVisible({ timeout: 20_000 });
    await shot(page, testInfo, `thread joins ${tag}`);

    // Rename, with a long name: one line here, and Kim's app gets the change.
    const long = "Planning the long weekend at the coast with everyone, snacks included";
    await page.getByRole("button", { name: /^Group info:/ }).click();
    await sheet.getByRole("textbox", { name: "Group name" }).fill(long);
    await sheet.getByRole("button", { name: "Save" }).click();
    await expect(thread.getByText(`You renamed the group to “${long}”`)).toHaveCount(1, { timeout: 10_000 });
    await expect(page.getByRole("button", { name: `Group info: ${long}` })).toBeVisible();
    await expect.poll(async () => (await eventsSeen(request, roomId, key)).some((e) => e.kind === "renamed" && e.value === long), { timeout: 20_000 }).toBe(true);

    // Crew: a shared group can go down to people only, and back. Kim hears about both.
    await sheet.getByRole("button", { name: `Remove ${NAME}` }).click();
    await expect(sheet.getByText("0 of 4 crew")).toBeVisible();
    await expect(sheet.getByText("No crew in this group.", { exact: false })).toBeVisible();
    await sheet.getByRole("button", { name: `Add ${NAME}` }).click();
    await expect(sheet.getByText("1 of 4 crew")).toBeVisible();
    await expect(thread.getByText(`You removed ${NAME}`)).toHaveCount(1, { timeout: 10_000 });
    await expect(thread.getByText(`You added ${NAME}`)).toHaveCount(1, { timeout: 10_000 });
    await expect.poll(async () => (await eventsSeen(request, roomId, key)).map((e) => e.kind).filter((k) => k.endsWith("crew") || k === "added"), { timeout: 20_000 }).toEqual(["removed_crew", "added"]);

    // You started the group, so you can take Bo out. The ask says plainly what Bo stops seeing.
    const people = sheet.getByRole("list", { name: "People in this group" });
    await expect(people.getByRole("listitem")).toHaveCount(5);
    await shot(page, testInfo, `panel many people ${tag}`);
    await people.getByRole("button", { name: "Remove Bo" }).click();
    const ask = page.getByRole("alertdialog", { name: "Remove Bo from the group?" }).or(page.getByRole("dialog", { name: "Remove Bo from the group?" }));
    await expect(ask).toContainText("Bo won't see anything sent here after this.");
    await expectInsideViewport(page, ask, "remove ask");
    await shot(page, testInfo, `remove ask ${tag}`);
    await ask.getByRole("button", { name: "Remove", exact: true }).click();
    await expect(people.getByRole("listitem")).toHaveCount(4);
    await expect(thread.getByText("You removed Bo")).toHaveCount(1, { timeout: 10_000 });
    const bo = await request.get(`${relay}/api/rooms/${roomId}`, { headers: as("bo") });
    expect(bo.status()).toBe(404);
    // Kim didn't start the group: the relay refuses her if she tries the same.
    const refused = await request.delete(`${relay}/api/rooms/${roomId}/members/u-lee`, { headers: as("kim") });
    expect(refused.status()).toBe(403);
    await sheet.getByRole("button", { name: "Done" }).click();

    // Kim renames the group from her app, then leaves.
    await announce(request, "kim", roomId, key, { kind: "renamed", value: "Beach" }, "renamed the group to “Beach”");
    await expect(thread.getByText("Kim renamed the group to “Beach”")).toHaveCount(1, { timeout: 20_000 });
    await expect(page.getByRole("button", { name: "Group info: Beach" })).toBeVisible({ timeout: 20_000 });
    await announce(request, "kim", roomId, key, { kind: "left", value: "" }, "left");
    await person(request, "kim", "delete", `/${roomId}/members/me`);
    await expect(thread.getByText("Kim left")).toHaveCount(1, { timeout: 20_000 });
    await expect(header).toHaveAccessibleName("Group members: Lee, Ana, Maxine Ops", { timeout: 20_000 });
    await shot(page, testInfo, `thread changes ${tag}`);
  });
}

test("removing someone changes the group's key: the people still in read what's sent next, the removed person can't", async ({ page, request }, testInfo) => {
  test.setTimeout(120_000);
  await openApp(page);
  await page.getByRole("button", { name: "Crew", exact: true }).click();
  await page.getByRole("button", { name: "New group chat" }).click();
  const dialog = page.getByRole("dialog", { name: "New group chat" });
  await dialog.getByRole("checkbox", { name: "Invite people" }).check({ force: true });
  await dialog.getByRole("button", { name: "Start chat" }).click();
  const sheet = page.getByRole("dialog", { name: "Group members" });
  const linkBox = sheet.getByRole("textbox", { name: "Invite link" });
  await expect(linkBox).toHaveValue(/#k=/);
  const link = await linkBox.inputValue();
  const key0 = keyOf(link);
  await sheet.getByRole("button", { name: "Done" }).click();

  // Kim, Lee and Bo join; each app says so with its public key in the sealed message.
  const pairs = { kim: keyPair(), lee: keyPair(), bo: keyPair() };
  let roomId = "";
  for (const who of ["kim", "lee", "bo"] as const) {
    const { room } = await person<{ room: { id: string } }>(request, who, "post", "/join", { code: link.split("#")[0] });
    roomId = room.id;
    const body = sealAt(key0, 0, { body: "joined", event: { kind: "joined", value: "" }, pk: pairs[who].pk });
    await person(request, who, "post", `/${roomId}/messages`, { client_id: `${who}-joined`, body });
  }
  const thread = page.getByTestId("group-thread");
  for (const who of ["Kim", "Lee", "Bo"]) await expect(thread.getByText(`${who} joined`)).toHaveCount(1, { timeout: 20_000 });
  await send(page, "before Bo goes");
  await expect.poll(async () => (await kimReads(request, roomId, key0)).some((m) => m.text === "before Bo goes"), { timeout: 20_000 }).toBe(true);

  // Remove Bo. The ask says what changes for Bo; the thread gets only the usual line.
  await page.getByRole("button", { name: /^Group members:/ }).click();
  await sheet.getByRole("list", { name: "People in this group" }).getByRole("button", { name: "Remove Bo" }).click();
  const ask = page.getByRole("alertdialog", { name: "Remove Bo from the group?" }).or(page.getByRole("dialog", { name: "Remove Bo from the group?" }));
  await expect(ask).toContainText("Bo won't see anything sent here after this. What was said before stays on their computer.");
  await expectInsideViewport(page, ask, "remove ask");
  await shot(page, testInfo, "rekey remove ask");
  await ask.getByRole("button", { name: "Remove", exact: true }).click();
  await expect(thread.getByText("You removed Bo")).toHaveCount(1, { timeout: 10_000 });
  await sheet.getByRole("button", { name: "Done" }).click();

  // The new key went out sealed with the old one, wrapped for Kim and Lee only.
  const rekeyMsg = async () =>
    (await kim<{ messages: Msg[] }>(request, "get", `/${roomId}/messages`)).messages.map((m) => openSealed(key0, m.body)).find((o) => o?.event?.kind === "rekey") ?? null;
  await expect.poll(async () => (await rekeyMsg()) !== null, { timeout: 20_000 }).toBe(true);
  const rekey = (await rekeyMsg())!;
  const grant = rekey.grant!;
  const samPk = rekey.pk!;
  expect(grant.e).toBe(1);
  expect(Object.keys(grant.to).sort()).toEqual(["u-kim", "u-lee"]);
  const key1 = unwrap(pairs.kim, samPk, roomId, 1, grant.to["u-kim"]);
  expect(key1).toBeTruthy();
  expect(key1).not.toBe(key0);
  expect(unwrap(pairs.lee, samPk, roomId, 1, grant.to["u-lee"])).toBe(key1);
  expect(unwrap(pairs.bo, samPk, roomId, 1, grant.to["u-kim"]), "Bo can't open Kim's copy").toBeNull();

  // What you send now: Kim and Lee open it with the new key; Bo's key (the old one) doesn't.
  await send(page, "plans without Bo");
  const sent = async () => (await kim<{ messages: Msg[] }>(request, "get", `/${roomId}/messages`)).messages.find((m) => openSealed(key1!, m.body)?.body === "plans without Bo");
  await expect.poll(async () => (await sent()) !== undefined, { timeout: 20_000 }).toBe(true);
  const msg = (await sent())!;
  expect(JSON.parse(msg.body).e).toBe(1);
  expect(openSealed(key0, msg.body), "Bo's key doesn't open it").toBeNull();
  // Earlier messages still open with the key everyone had then.
  expect((await kimReads(request, roomId, key0)).some((m) => m.text === "before Bo goes")).toBe(true);

  // Kim answers with the new key, and it shows. No line about the key in the thread.
  await kim(request, "post", `/${roomId}/messages`, { client_id: "kim-after", body: sealAt(key1!, 1, { body: "count me in", pk: pairs.kim.pk }) });
  await expect(thread.getByText("count me in")).toBeVisible({ timeout: 20_000 });
  await expect(thread.getByText("changed the group")).toHaveCount(0);
  await expect(thread.getByText("couldn't be opened")).toHaveCount(0);
  await shot(page, testInfo, "rekey thread after removal");

  // Bo comes back with the link he still has, from another app that doesn't check, and asks for the key.
  // Your app takes him out again: no join line, not listed, no key.
  await person(request, "bo", "post", "/join", { code: link.split("#")[0] });
  const boSays = (kind: string) =>
    person(request, "bo", "post", `/${roomId}/messages`, { client_id: `bo-${kind}-again`, body: sealAt(key0, 0, { body: kind, event: { kind, value: "" }, pk: pairs.bo.pk }) });
  await boSays("joined");
  await boSays("key");
  await expect.poll(async () => (await request.get(`${relay}/api/rooms/${roomId}`, { headers: as("bo") })).status(), { timeout: 20_000 }).toBe(404);
  const header = page.getByRole("button", { name: /^Group members:/ });
  await expect(header).toHaveAccessibleName("Group members: Kim, Lee", { timeout: 20_000 });
  await page.waitForTimeout(4000); // a push round or so, for a key that mustn't go out
  await expect(thread.getByText("Bo joined")).toHaveCount(1);
  const grants = (await kim<{ messages: Msg[] }>(request, "get", `/${roomId}/messages`)).messages.flatMap((m) => openSealed(key0, m.body)?.grant ?? openSealed(key1!, m.body)?.grant ?? []);
  expect(grants.length).toBeGreaterThan(0);
  expect(grants.filter((g) => "u-bo" in g.to)).toEqual([]);
  await shot(page, testInfo, "rekey removed person back with old link");
});

test("removed from someone's group: the old link doesn't get you back in", async ({ page, request }, testInfo) => {
  test.setTimeout(90_000);
  // Kim starts a group, Sam (you) joins with her link, then Kim removes Sam.
  const { room } = await kim<{ room: { id: string } }>(request, "post", "", { title: "Book club" });
  const { invite } = await kim<{ invite: { code: string } }>(request, "post", `/${room.id}/invites`);
  const key = newKey();
  const link = `https://tryzwork.app/join/${invite.code}#k=${key}`;
  await openApp(page);
  await page.getByRole("button", { name: "Crew", exact: true }).click();
  await page.getByRole("button", { name: "Join a group" }).click();
  let dialog = page.getByRole("dialog", { name: "Join a group chat" });
  await dialog.getByRole("textbox", { name: /Paste the invite link/ }).fill(link);
  await dialog.getByRole("button", { name: "Join", exact: true }).click();
  const thread = page.getByTestId("group-thread");
  await expect(thread.getByText("You joined")).toBeVisible({ timeout: 20_000 });
  // Kim's app says so first, then takes Sam out, the way the app does.
  await kim(request, "post", `/${room.id}/messages`, { client_id: "kim-removed", body: seal(key, "removed Sam", { kind: "removed", value: "Sam", user: "u-sam" }) });
  await expect(thread.getByText("Kim removed you")).toBeVisible({ timeout: 20_000 });
  await person(request, "kim", "delete", `/${room.id}/members/u-sam`);
  const chatsBefore = ((await (await request.get(`${backend}/api/chats`, { headers })).json()) as { chats: unknown[] }).chats.length;

  // The same link again: it says the invite has expired, and no new chat is left behind.
  await page.getByRole("button", { name: "Crew", exact: true }).click();
  await page.getByRole("button", { name: "Join a group" }).click();
  dialog = page.getByRole("dialog", { name: "Join a group chat" });
  await dialog.getByRole("textbox", { name: /Paste the invite link/ }).fill(link);
  await dialog.getByRole("button", { name: "Join", exact: true }).click();
  await expect(dialog.getByTestId("join-group-error")).toHaveText("That invite link has expired or was turned off. Ask for a new one.", { timeout: 20_000 });
  await shot(page, testInfo, "rejoin after removal refused");
  expect((await request.get(`${relay}/api/rooms/${room.id}`, { headers: as("sam") })).status()).toBe(404);
  expect(((await (await request.get(`${backend}/api/chats`, { headers })).json()) as { chats: unknown[] }).chats.length).toBe(chatsBefore);
  // Kim's group never heard Sam join again.
  expect((await eventsSeen(request, room.id, key)).filter((e) => e.kind === "joined")).toHaveLength(1);
});

test("a new group can start with people only: the panel opens with a link, Kim joins, and nobody's crew answers", async ({ page, request }, testInfo) => {
  test.setTimeout(90_000);
  await openApp(page);
  await page.getByRole("button", { name: "Crew", exact: true }).click();
  await page.getByRole("button", { name: "New group chat" }).click();
  const dialog = page.getByRole("dialog", { name: "New group chat" });
  await expect(dialog.getByRole("button", { name: "Start chat" })).toBeDisabled();
  await dialog.getByRole("checkbox", { name: "Invite people" }).check({ force: true });
  await shot(page, testInfo, "new group invite option");
  await dialog.getByRole("button", { name: "Start chat" }).click();

  const sheet = page.getByRole("dialog", { name: "Group members" });
  const linkBox = sheet.getByRole("textbox", { name: "Invite link" });
  await expect(linkBox).toHaveValue(/#k=/);
  await expect(sheet.getByText("0 of 4 crew")).toBeVisible();
  const link = await linkBox.inputValue();
  await shot(page, testInfo, "new group panel");
  await sheet.getByRole("button", { name: "Done" }).click();

  const roomId = await joins(request, "kim", link);
  const thread = page.getByTestId("group-thread");
  await expect(thread.getByText("Kim joined")).toBeVisible({ timeout: 20_000 });
  await expect(page.getByRole("button", { name: "Group members: Kim" })).toBeVisible({ timeout: 20_000 });
  await send(page, "Just us two for now");
  await expect.poll(async () => (await kimReads(request, roomId, keyOf(link))).some((m) => m.text === "Just us two for now"), { timeout: 20_000 }).toBe(true);
  // No crew in the group: nobody's crew answers, and the sidebar shows it as a group with the last sender.
  await page.waitForTimeout(1500);
  await expect(page.getByRole("button", { name: "Stop", exact: true })).toHaveCount(0);
  await kimSays(request, roomId, keyOf(link), "sure, connecting git");
  await expect(thread.getByText("sure, connecting git")).toBeVisible({ timeout: 20_000 });
  await page.getByRole("button", { name: "Crew", exact: true }).click();
  await expect(page.getByTestId("group-row-preview").first()).toHaveText("Kim: sure, connecting git", { timeout: 20_000 });
  await expect(page.getByRole("button", { name: "Group chat Kim: sure, connecting git" })).toBeVisible();
  await shot(page, testInfo, "sidebar group row");
});
