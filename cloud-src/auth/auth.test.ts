// Runs the real sign-in server against an empty Postgres database, with Google
// and email stubbed. DATABASE_URL must point at a throwaway database:
//   DATABASE_URL=postgres://postgres@127.0.0.1:5432/auth_test bun test
import { afterAll, beforeAll, expect, mock, test } from "bun:test";
import { $ } from "bun";
import { Pool } from "pg";

const API = "https://api.tryzwork.app";
const WEB = "https://app.tryzwork.app";
const DATABASE_URL = process.env.DATABASE_URL ?? "";
if (!/@(127\.0\.0\.1|localhost)[:/]/.test(DATABASE_URL)) throw new Error("DATABASE_URL must be a local test database");

Object.assign(process.env, {
  BETTER_AUTH_SECRET: "test-secret-test-secret-test-secret",
  BETTER_AUTH_URL: API,
  GOOGLE_CLIENT_ID: "test-client",
  GOOGLE_CLIENT_SECRET: "test-secret",
  SMTP_HOST: "smtp.test",
  SMTP_USER: "u",
  SMTP_PASS: "p",
});

const mail: { to: string; subject: string; text: string; replyTo?: string }[] = [];
let mailBroken = false;
mock.module("nodemailer", () => ({
  default: { createTransport: () => ({ sendMail: async (m: (typeof mail)[number]) => {
    if (mailBroken) throw new Error("mail server down");
    mail.push(m);
  } }) },
}));

// Whoever Google says is signing in next.
let googleUser: Record<string, unknown> = {};
const b64 = (o: unknown) => Buffer.from(JSON.stringify(o)).toString("base64url");
globalThis.fetch = (async (input: RequestInfo | URL) => {
  const url = input instanceof Request ? input.url : String(input);
  if (url !== "https://oauth2.googleapis.com/token") throw new Error(`unexpected request to ${url}`);
  const now = Math.floor(Date.now() / 1000);
  const claims = { iss: "https://accounts.google.com", aud: "test-client", iat: now, exp: now + 3600, ...googleUser };
  return Response.json({ access_token: "at", expires_in: 3600, id_token: `${b64({ alg: "RS256" })}.${b64(claims)}.c2ln` });
}) as typeof fetch;

const db = new Pool({ connectionString: DATABASE_URL });
let app: { fetch: (r: Request) => Response | Promise<Response> };

beforeAll(async () => {
  await $`./node_modules/.bin/auth migrate --config ./config.ts --yes`.quiet();
  app = (await import("./index")).default;
}, 60_000); // a busy machine needs more than the usual 5 seconds for this
afterAll(() => db.end());

const cookies = (r: Response) => r.headers.getSetCookie().map((c) => c.split(";")[0]).join("; ");
const get = (path: string, cookie = "") => app.fetch(new Request(API + path, { headers: { cookie } }));
const post = (path: string, body: unknown, cookie = "") =>
  app.fetch(
    new Request(API + path, {
      method: "POST",
      headers: { "content-type": "application/json", origin: WEB, cookie },
      body: JSON.stringify(body),
    }),
  );
const newEmail = () => `person-${crypto.randomUUID()}@example.com`;
const signUp = (email: string, password: string) => post("/api/auth/sign-up/email", { name: "Person", email, password });
const signIn = (email: string, password: string) => post("/api/auth/sign-in/email", { email, password });
// What the cloud API asks to find out who a cookie belongs to.
const session = async (cookie: string) => (await get("/api/auth/get-session", cookie)).json();

async function mailedPath(email: string, subject: string) {
  await Bun.sleep(20);
  const message = mail.findLast((m) => m.to === email && m.subject.startsWith(subject));
  const url = new URL(message!.text.match(/https:\S+/)![0]);
  return url.pathname + url.search;
}

async function googleSignIn(user: Record<string, unknown>) {
  googleUser = { sub: `g-${user.email}`, name: "Person", email_verified: true, ...user };
  const start = await get(`/api/auth/web/google?callbackURL=${encodeURIComponent(WEB)}`);
  const state = new URL(start.headers.get("location")!).searchParams.get("state");
  return get(`/api/auth/callback/google?code=c&state=${state}`, cookies(start));
}

const providers = async (email: string) =>
  (await db.query(`SELECT a."providerId" FROM account a JOIN "user" u ON u.id = a."userId" WHERE u.email = $1 ORDER BY 1`, [email])).rows.map(
    (r) => r.providerId,
  );

test("email: sign up, verify, sign in, reset the password, sign out", async () => {
  const email = newEmail();
  expect((await signUp(email, "first-password")).status).toBe(200);
  expect((await signIn(email, "first-password")).status).toBe(403);
  expect((await get(await mailedPath(email, "Verify"))).status).toBe(302);

  const signedIn = await signIn(email, "first-password");
  expect(signedIn.status).toBe(200);
  const cookie = cookies(signedIn);
  expect(cookie).toStartWith("__Secure-better-auth.session_token=");
  expect((await session(cookie)).user).toMatchObject({ email, name: "Person", emailVerified: true });

  await post("/api/auth/request-password-reset", { email, redirectTo: `${WEB}/reset` });
  const reset = await get(await mailedPath(email, "Reset"));
  const token = new URL(reset.headers.get("location")!).searchParams.get("token");
  expect((await post("/api/auth/reset-password", { token, newPassword: "second-password" })).status).toBe(200);
  expect((await signIn(email, "first-password")).status).toBe(401);
  expect((await signIn(email, "second-password")).status).toBe(200);

  expect((await post("/api/auth/sign-out", {}, cookie)).status).toBe(200);
  expect(await session(cookie)).toBeNull();
});

test("Google: a new person gets an account and comes back to the same one", async () => {
  const email = newEmail();
  const first = await googleSignIn({ email });
  expect(first.headers.get("location")).toBe(WEB);
  const { user } = await session(cookies(first));
  expect(user).toMatchObject({ email, emailVerified: true });
  expect((await session(cookies(await googleSignIn({ email })))).user.id).toBe(user.id);
  expect(await providers(email)).toEqual(["google"]);
});

test("Google: a verified account keeps its password and gains Google", async () => {
  const email = newEmail();
  await signUp(email, "my-password");
  await get(await mailedPath(email, "Verify"));
  const { id } = (await session(cookies(await signIn(email, "my-password")))).user;
  expect((await session(cookies(await googleSignIn({ email })))).user.id).toBe(id);
  expect(await providers(email)).toEqual(["credential", "google"]);
  expect((await signIn(email, "my-password")).status).toBe(200);
});

test("Google: an account that was never verified starts fresh", async () => {
  const email = newEmail();
  await signUp(email, "early-password");
  expect((await session(cookies(await googleSignIn({ email })))).user).toMatchObject({ email, emailVerified: true });
  expect(await providers(email)).toEqual(["google"]);
  expect((await signIn(email, "early-password")).status).toBe(401);
});

test("Google: an email Google has not confirmed joins nothing", async () => {
  const email = newEmail();
  await signUp(email, "early-password");
  const refused = await googleSignIn({ email, email_verified: false });
  expect(refused.headers.get("location")).toBe(`${WEB}/?error=account_not_linked`);
  expect(cookies(refused)).not.toContain("session_token");
  expect(await providers(email)).toEqual(["credential"]);
});

test("Google start routes set the state cookie and only return to our origins", async () => {
  for (const [route, status] of [["web", 302], ["desktop", 200]] as const) {
    const path = `/api/auth/${route}/google`;
    const ok = await get(`${path}?callbackURL=${encodeURIComponent(WEB)}`);
    expect(ok.status).toBe(status);
    expect(ok.headers.get("location")).toStartWith("https://accounts.google.com/o/oauth2/v2/auth?");
    const state = ok.headers.getSetCookie().find((c) => c.startsWith("__Secure-better-auth.state="));
    expect(state).toMatch(/Secure/);
    expect(state).toMatch(/SameSite=None/i);

    expect((await get(path)).status).toBe(400);
    for (const bad of ["https://example.org", "https://app.tryzwork.app.example.org", "//example.org", "javascript:alert(1)"]) {
      const q = encodeURIComponent(bad);
      expect((await get(`${path}?callbackURL=${q}`)).status).toBe(403);
      expect((await get(`${path}?callbackURL=${encodeURIComponent(WEB)}&errorCallbackURL=${q}`)).status).toBe(403);
    }
  }
});

test("guessing passwords is stopped per visitor, never for our own API", async () => {
  const email = newEmail();
  await signUp(email, "right-password");
  const guess = async (from?: string, path = "/api/auth/sign-in/email", body: unknown = { email, password: "wrong-password" }) => {
    const headers = { "content-type": "application/json", origin: WEB, ...(from && { "x-forwarded-for": from }) };
    return (await app.fetch(new Request(API + path, { method: "POST", headers, body: JSON.stringify(body) }))).status;
  };
  const times = async (n: number, ask: () => Promise<number>) => {
    const answers: number[] = [];
    for (let i = 0; i < n; i++) answers.push(await ask());
    return answers;
  };
  expect(await times(5, () => guess("203.0.113.7"))).toEqual([401, 401, 401, 429, 429]);
  expect(await guess("203.0.113.8")).toBe(401);
  expect(await times(5, () => guess())).toEqual([401, 401, 401, 401, 401]);
  // Ten colleagues behind one address, all pressing "Continue with Google".
  const google = () => guess("203.0.113.9", "/api/auth/sign-in/social", { provider: "google", callbackURL: WEB });
  expect(await times(10, google)).toEqual(Array(10).fill(200));
}, 20_000);

test("the owner's emails go out once, together when several come in, and wait when mail is down", async () => {
  const { sendOwnerMail } = await import("./index");
  const minutes = (n: number) => Date.now() + n * 60_000;
  const owners = () => mail.filter((m) => m.to === "owner@example.com");
  const add = (subject: string, reply: string | null = null) =>
    db.query("INSERT INTO owner_mail (recipients, subject, body, reply_to) VALUES ('owner@example.com', $1, $2, $3)", [
      subject,
      `What happened in ${subject}\nReply to this email to answer them.`,
      reply,
    ]);
  await db.query("DROP TABLE IF EXISTS owner_mail");
  await sendOwnerMail(minutes(0)); // no table yet: nothing breaks
  await db.query(
    "CREATE TABLE owner_mail (id BIGSERIAL PRIMARY KEY, recipients TEXT NOT NULL, subject TEXT NOT NULL, body TEXT NOT NULL, reply_to TEXT, created_at TIMESTAMPTZ NOT NULL DEFAULT NOW())",
  );

  await add("Problem report ZW-1", "ann@example.com");
  await sendOwnerMail(minutes(0));
  expect(owners()).toHaveLength(1);
  expect(owners()[0]).toMatchObject({ subject: "zWork: Problem report ZW-1", replyTo: "ann@example.com" });

  await add("Problem report ZW-2", "bob@example.com");
  await add("Problem report ZW-3");
  await sendOwnerMail(minutes(5));
  expect(owners()).toHaveLength(1);

  mailBroken = true;
  await sendOwnerMail(minutes(11));
  mailBroken = false;
  await sendOwnerMail(minutes(22));
  expect(owners()).toHaveLength(2);
  expect(owners()[1].subject).toBe("zWork: 2 new reports");
  expect(owners()[1].replyTo).toBeUndefined();
  expect(owners()[1].text).toContain("What happened in Problem report ZW-2");
  expect(owners()[1].text).not.toContain("Reply to this email");

  await sendOwnerMail(minutes(40));
  expect(owners()).toHaveLength(2);
});
