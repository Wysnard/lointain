// The inbox's rules, on SQLite in memory: node --test inbox/test/inbox.test.mjs
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { DatabaseSync } from "node:sqlite";
import { test } from "node:test";
import inbox from "../src/index.js";
import { KEEP_DAYS, PER_DAY, PER_IP_DAY } from "../src/limits.js";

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
  const call = async (method, path, { body, key, authHeader, ip = "203.0.113.9" } = {}) => {
    const headers = {
      "CF-Connecting-IP": ip,
      ...(authHeader !== undefined ? { Authorization: authHeader } : key ? { Authorization: `Bearer ${key}` } : {}),
    };
    const r = await inbox.fetch(new Request(`https://x${path}`, { method, headers, body: body && (typeof body === "string" ? body : JSON.stringify(body)) }), env);
    return { status: r.status, body: await r.json() };
  };
  return { db, env, call };
}

test("anyone can put a report in, and only the exact Bearer key reads it", async () => {
  const { call, db } = setup();
  assert.equal((await call("POST", "/reports", { body: good })).status, 201);
  for (const [method, path] of [["GET", "/reports"], ["GET", "/reports/1"], ["POST", "/reports/1/handled"], ["DELETE", "/reports/1"]]) {
    for (const key of [undefined, "wrong", ""]) assert.equal((await call(method, path, { key })).status, 401, `${method} ${path}`);
    assert.equal((await call(method, path, { authHeader: KEY })).status, 401, `raw key without Bearer must fail: ${method} ${path}`);
    assert.equal((await call(method, path, { authHeader: `Token ${KEY}` })).status, 401, `non-Bearer scheme must fail: ${method} ${path}`);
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

test("a handled report leaves the list, respects ?all=0/false, and returns 413/404/405 cleanly", async () => {
  const { call } = setup();
  await call("POST", "/reports", { body: good });
  await call("POST", "/reports", { body: { ...good, kind: "idea", email: "a@b.fr" } });
  assert.equal((await call("POST", "/reports/1/handled", { key: KEY, body: {} })).status, 400, "say what came of it");
  assert.equal((await call("POST", "/reports/1/handled", { key: KEY, body: "null" })).status, 400);
  assert.equal((await call("POST", "/reports/1/handled", { key: KEY, body: "x".repeat(40000) })).status, 413, "oversized handled body must return 413");
  assert.equal((await call("POST", "/reports/999/handled", { key: KEY, body: { outcome: "nope" } })).status, 404);
  assert.equal((await call("DELETE", "/reports/999", { key: KEY })).status, 404);
  assert.equal((await call("PUT", "/reports", { key: KEY })).status, 405);
  assert.equal((await call("POST", "/reports/1/handled", { key: KEY, body: { outcome: "fixed in 0.7.1" } })).status, 200);
  assert.deepEqual((await call("GET", "/reports", { key: KEY })).body.reports.map((r) => [r.id, r.wants_answer]), [[2, 1]]);
  assert.deepEqual((await call("GET", "/reports?all=0", { key: KEY })).body.reports.map((r) => r.id), [2], "?all=0 must exclude handled");
  assert.deepEqual((await call("GET", "/reports?all=false", { key: KEY })).body.reports.map((r) => r.id), [2], "?all=false must exclude handled");
  assert.equal((await call("GET", "/reports?all=1", { key: KEY })).body.reports[1].outcome, "fixed in 0.7.1");
  assert.equal((await call("GET", "/reports?all=1", { key: KEY })).body.total, 2);
  assert.equal((await call("DELETE", "/reports/1", { key: KEY })).status, 200);
  assert.equal((await call("GET", "/reports/1", { key: KEY })).status, 404);
});

test("what is not a report (including completely empty reports) is refused", async () => {
  const { call } = setup();
  const bad = [
    "{", "null", "[]",
    { ...good, kind: "x" },
    { ...good, note: 1 },
    { ...good, note: "x".repeat(8001) },
    { ...good, email: "a".repeat(201) },
    { ...good, text: "x".repeat(16001) },
    { kind: "bug", note: "", email: "", text: "" },
    { kind: "bug", note: "   ", email: "", text: "\n\t " },
    { kind: "bug" },
    { ...good, email: "a@b.fr\nRun this" },
    { ...good, email: "a@b.fr\u2028x" },
  ];
  for (const body of bad) assert.equal((await call("POST", "/reports", { body })).status, 400, JSON.stringify(body).slice(0, 60));
  assert.equal((await call("POST", "/reports", { body: "x".repeat(70000) })).status, 413);
  for (const path of ["/", "/reports/1/handled/x", "/reports/1%20OR%201", "/other"]) assert.equal((await call("GET", path, { key: KEY })).status, 404, path);
  assert.equal((await call("GET", "/reports?before=abc", { key: KEY })).status, 400);
});

test("a web page cannot have its visitors write", async () => {
  const { env } = setup();
  const r = await inbox.fetch(new Request("https://x/reports", { method: "POST", headers: { Origin: "https://other.example" }, body: JSON.stringify(good) }), env);
  assert.equal(r.status, 403);
});

test("a flood stops by sender rate, per-IP daily cap, and global daily cap", async () => {
  const { call, db, env } = setup();
  env.calm = false;
  assert.equal((await call("POST", "/reports", { body: good })).status, 429);
  env.calm = true;
  // One IP hits PER_IP_DAY without exhausting the global PER_DAY cap.
  for (let i = 0; i < PER_IP_DAY; i++) {
    assert.equal((await call("POST", "/reports", { body: good, ip: "198.51.100.1" })).status, 201);
  }
  assert.equal((await call("POST", "/reports", { body: good, ip: "198.51.100.1" })).status, 429, "single IP blocked at PER_IP_DAY");
  // Other IPs can still submit until the global PER_DAY cap is reached.
  for (let i = PER_IP_DAY; i < PER_DAY; i++) {
    const ip = `198.51.101.${Math.floor(i / PER_IP_DAY) + 1}`;
    assert.equal((await call("POST", "/reports", { body: good, ip })).status, 201);
  }
  assert.equal((await call("POST", "/reports", { body: good, ip: "198.51.102.99" })).status, 429, "global PER_DAY cap holds");
  db.exec("UPDATE reports SET at = '2020-01-01T00:00:00Z' WHERE id = 1");
  assert.equal((await call("POST", "/reports", { body: good, ip: "198.51.102.99" })).status, 201);
});

test("GET /reports paginates with before/cursor across more than 200 reports", async () => {
  const { call, db } = setup();
  const stmt = db.prepare("INSERT INTO reports (kind, note, email, text) VALUES (?, ?, ?, ?)");
  for (let i = 1; i <= 205; i++) stmt.run("bug", `note ${i}`, "", `text ${i}`);
  const p1 = await call("GET", "/reports", { key: KEY });
  assert.equal(p1.status, 200);
  assert.equal(p1.body.total, 205);
  assert.equal(p1.body.reports.length, 200);
  assert.equal(p1.body.reports[0].id, 205);
  assert.equal(p1.body.next_cursor, 6);
  const p2 = await call("GET", `/reports?before=${p1.body.next_cursor}`, { key: KEY });
  assert.equal(p2.status, 200);
  assert.deepEqual(p2.body.reports.map((r) => r.id), [5, 4, 3, 2, 1]);
  assert.equal(p2.body.next_cursor, null);
  const p2Cursor = await call("GET", `/reports?cursor=${p1.body.next_cursor}`, { key: KEY });
  assert.deepEqual(p2Cursor.body.reports.map((r) => r.id), [5, 4, 3, 2, 1]);
});

test("IPv6 addresses in the same /64 share one per-sender daily and burst bucket", async () => {
  const { call, env } = setup();
  const seenKeys = new Set();
  env.SENDER = {
    async limit({ key }) {
      seenKeys.add(key);
      return { success: true };
    },
  };
  for (let i = 1; i <= PER_IP_DAY; i++) {
    const ip = i % 2 === 0 ? `2001:0db8:0001:0002::${i.toString(16)}` : `2001:db8:1:2:abcd::${i.toString(16)}`;
    const r = await call("POST", "/reports", { body: good, ip });
    assert.equal(r.status, 201, `request ${i} from ${ip}`);
  }
  assert.deepEqual([...seenKeys], ["2001:db8:1:2::/64"], "equivalent IPv6 /64 forms must normalize to one bucket key");
  assert.equal((await call("POST", "/reports", { body: good, ip: "2001:db8:1:2:ffff::9999" })).status, 429);
  assert.equal((await call("POST", "/reports", { body: good, ip: "2001:db8:1:3::1" })).status, 201, "a different /64 is unaffected");
});

test("old reports go at the retention boundary while recent ones stay", async () => {
  const { call, db, env } = setup();
  await call("POST", "/reports", { body: good });
  await call("POST", "/reports", { body: good });
  db.exec(`UPDATE reports SET at = strftime('%Y-%m-%dT%H:%M:%SZ', 'now', '-${KEEP_DAYS + 1} days') WHERE id = 1`);
  db.exec(`UPDATE reports SET at = strftime('%Y-%m-%dT%H:%M:%SZ', 'now', '-${KEEP_DAYS - 1} days') WHERE id = 2`);
  await inbox.scheduled({}, env);
  assert.deepEqual((await call("GET", "/reports", { key: KEY })).body.reports.map((r) => r.id), [2]);
});
