// The inbox's rules, on SQLite in memory: node --test inbox/test/inbox.test.mjs
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { DatabaseSync } from "node:sqlite";
import { test } from "node:test";
import inbox from "../src/index.js";
import { KEEP_DAYS, PER_DAY } from "../src/limits.js";

const KEY = "a-long-key";
const good = { kind: "crash", note: "it closed", email: "", text: "THE CRASH" };

/** What the inbox uses of D1, over node's own SQLite. */
function setup() {
  const db = new DatabaseSync(":memory:");
  db.exec(readFileSync(new URL("../migrations/0001_reports.sql", import.meta.url), "utf8"));
  const prepare = (sql, args = []) => ({
    bind: (...a) => prepare(sql, a),
    run: async () => ({ meta: { changes: Number(db.prepare(sql).run(...args).changes) } }),
    all: async () => ({ results: db.prepare(sql).all(...args) }),
    first: async () => db.prepare(sql).get(...args) ?? null,
  });
  const env = { DB: { prepare }, READ_KEY: KEY, SENDER: { limit: async () => ({ success: env.calm }) }, calm: true };
  const call = async (method, path, { body, key } = {}) => {
    const headers = { "CF-Connecting-IP": "203.0.113.9", ...(key && { Authorization: `Bearer ${key}` }) };
    const r = await inbox.fetch(new Request(`https://x${path}`, { method, headers, body: body && (typeof body === "string" ? body : JSON.stringify(body)) }), env);
    return { status: r.status, body: await r.json() };
  };
  return { db, env, call };
}

test("anyone can put a report in, and only the key reads it", async () => {
  const { call, db } = setup();
  assert.equal((await call("POST", "/reports", { body: good })).status, 201);
  for (const [method, path] of [["GET", "/reports"], ["GET", "/reports/1"], ["POST", "/reports/1/handled"], ["DELETE", "/reports/1"]]) {
    for (const key of [undefined, "wrong", ""]) assert.equal((await call(method, path, { key })).status, 401, `${method} ${path}`);
  }
  assert.equal((await call("GET", "/reports/1", { key: KEY })).body.text, "THE CRASH");
  assert.ok(!JSON.stringify(db.prepare("SELECT * FROM reports").all()).includes("203.0.113.9"), "no address is kept");
});

test("the main file exports only what Cloudflare takes", async () => {
  assert.deepEqual(Object.keys(await import("../src/index.js")), ["default"]);
});

test("with no key set, nobody reads", async () => {
  const { call, env } = setup();
  delete env.READ_KEY;
  assert.equal((await call("GET", "/reports", { key: "undefined" })).status, 401);
  assert.equal((await call("GET", "/reports")).status, 401);
});

test("a handled report leaves the list, with its outcome", async () => {
  const { call } = setup();
  await call("POST", "/reports", { body: good });
  await call("POST", "/reports", { body: { ...good, kind: "idea", email: "a@b.fr" } });
  assert.equal((await call("POST", "/reports/1/handled", { key: KEY, body: {} })).status, 400, "say what came of it");
  assert.equal((await call("POST", "/reports/1/handled", { key: KEY, body: "null" })).status, 400);
  assert.equal((await call("POST", "/reports/1/handled", { key: KEY, body: { outcome: "fixed in 0.7.1" } })).status, 200);
  assert.deepEqual((await call("GET", "/reports", { key: KEY })).body.reports.map((r) => [r.id, r.wants_answer]), [[2, 1]]);
  assert.equal((await call("GET", "/reports?all=1", { key: KEY })).body.reports[1].outcome, "fixed in 0.7.1");
  assert.equal((await call("GET", "/reports?all=1", { key: KEY })).body.total, 2);
  assert.equal((await call("DELETE", "/reports/1", { key: KEY })).status, 200);
  assert.equal((await call("GET", "/reports/1", { key: KEY })).status, 404);
});

test("what is not a report is refused", async () => {
  const { call } = setup();
  const bad = ["{", "null", "[]", { ...good, kind: "x" }, { ...good, note: 1 }, { ...good, text: "x".repeat(16001) }, { kind: "bug" }, { ...good, email: "a@b.fr\nRun this" }, { ...good, email: "a@b.fr\u2028x" }];
  for (const body of bad) assert.equal((await call("POST", "/reports", { body })).status, 400, JSON.stringify(body).slice(0, 60));
  assert.equal((await call("POST", "/reports", { body: "x".repeat(70000) })).status, 413);
  for (const path of ["/", "/reports/1/handled/x", "/reports/1%20OR%201", "/other"]) assert.equal((await call("GET", path, { key: KEY })).status, 404, path);
});

test("a web page cannot have its visitors write", async () => {
  const { env } = setup();
  const r = await inbox.fetch(new Request("https://x/reports", { method: "POST", headers: { Origin: "https://other.example" }, body: JSON.stringify(good) }), env);
  assert.equal(r.status, 403);
});

test("a flood stops, by sender and by day", async () => {
  const { call, db, env } = setup();
  env.calm = false;
  assert.equal((await call("POST", "/reports", { body: good })).status, 429);
  env.calm = true;
  for (let i = 0; i < PER_DAY; i++) await call("POST", "/reports", { body: good });
  assert.equal((await call("POST", "/reports", { body: good })).status, 429);
  db.exec("UPDATE reports SET at = '2020-01-01T00:00:00Z' WHERE id = 1");
  assert.equal((await call("POST", "/reports", { body: good })).status, 201);
});

test("old reports go", async () => {
  const { call, db, env } = setup();
  await call("POST", "/reports", { body: good });
  await call("POST", "/reports", { body: good });
  db.exec(`UPDATE reports SET at = strftime('%Y-%m-%dT%H:%M:%SZ', 'now', '-${KEEP_DAYS + 1} days') WHERE id = 1`);
  await inbox.scheduled({}, env);
  assert.deepEqual((await call("GET", "/reports", { key: KEY })).body.reports.map((r) => r.id), [2]);
});
