// The inbox for Lointain's crash reports and feedback. Anyone may put a report in; only who has the
// key (the secret READ_KEY) may read. How it is run and read: docs/agents/reports.md.
//
//   POST   /reports              { kind, note, email, text }   anyone, within the limits below
//   GET    /reports?all=1        the list, newest first (only new ones without `all`)
//   GET    /reports/ID           one, whole
//   POST   /reports/ID/handled   { outcome }
//   DELETE /reports/ID

import { KEEP_DAYS, PER_DAY, PER_IP_DAY } from "./limits.js";

const MAX_BODY = 32 * 1024;
const KINDS = ["crash", "page", "bug", "idea"];
/** The most each part may be, in characters. The app stops a person well before. */
const MAX = { note: 8000, email: 200, text: 16000 };
const MAX_TRACKED_IPS = 4096;

/**
 * Ephemeral per-UTC-day IP counts, scoped per DB instance in tests and per Worker isolate in
 * production. Intentionally kept in memory (never written to D1) so the inbox persists zero
 * network addresses; Cloudflare's distributed `SENDER` rate limiter enforces cross-isolate bursts.
 */
const ipDayStores = new WeakMap();

function ipDayBucket(env) {
  const keyObj = env?.DB ?? env;
  const day = new Date().toISOString().slice(0, 10);
  let store = ipDayStores.get(keyObj);
  if (!store || store.day !== day) {
    store = { day, counts: new Map() };
    ipDayStores.set(keyObj, store);
  }
  return store.counts;
}

const json = (body, status = 200) => Response.json(body, { status, headers: { "Cache-Control": "no-store" } });
const no = (status, error) => json({ error }, status);

/** Compares digests, so the time it takes says nothing about the key. */
async function hasKey(request, env) {
  if (!env.READ_KEY) return false;
  const auth = request.headers.get("Authorization") ?? "";
  if (!auth.startsWith("Bearer ")) return false;
  const given = auth.slice("Bearer ".length);
  const digest = async (s) => new Uint8Array(await crypto.subtle.digest("SHA-256", new TextEncoder().encode(s)));
  const [a, b] = await Promise.all([digest(given), digest(env.READ_KEY)]);
  return a.reduce((diff, x, i) => diff | (x ^ b[i]), 0) === 0;
}

/** The body, or null once it is past the limit: `Content-Length` may be missing or wrong. */
async function read(request) {
  const reader = request.body?.getReader();
  const parts = [];
  for (let size = 0; reader; ) {
    const { done, value } = await reader.read();
    if (done) break;
    size += value.length;
    if (size > MAX_BODY) return null;
    parts.push(value);
  }
  return new Blob(parts).text();
}

async function take(request, env) {
  // Lointain names no origin, and a browser always does: no web page can have its visitors write here.
  if (request.headers.has("Origin")) return no(403, "not from a page");
  // The address is only counted in memory and never stored in the database.
  const from = request.headers.get("CF-Connecting-IP") ?? "unknown";
  if (!(await env.SENDER.limit({ key: from })).success) return no(429, "too many reports");
  const counts = ipDayBucket(env);
  if ((counts.get(from) ?? 0) >= PER_IP_DAY) return no(429, "too many reports from this sender today");
  const body = await read(request);
  if (body === null) return no(413, "too large");
  let r;
  try {
    r = JSON.parse(body);
  } catch {
    return no(400, "not JSON");
  }
  if (!KINDS.includes(r?.kind)) return no(400, "kind");
  for (const [part, max] of Object.entries(MAX)) {
    if (typeof r[part] !== "string" || r[part].length > max) return no(400, part);
  }
  if (!r.text.trim() && !r.note.trim()) return no(400, "empty report");
  // One line with no spaces: whoever reads it must not take it for more than an address.
  if (/[\s\p{C}]/u.test(r.email)) return no(400, "email");
  // One statement, so two reports at once cannot both be the last of the day.
  const put = await env.DB.prepare(
    `INSERT INTO reports (kind, note, email, text) SELECT ?, ?, ?, ?
     WHERE (SELECT count(*) FROM reports WHERE at > strftime('%Y-%m-%dT%H:%M:%SZ', 'now', '-1 day')) < ?`,
  ).bind(r.kind, r.note, r.email, r.text, PER_DAY).run();
  if (!put.meta.changes) return no(429, "too many reports today");
  if (counts.size >= MAX_TRACKED_IPS && !counts.has(from)) {
    counts.delete(counts.keys().next().value);
  }
  counts.set(from, (counts.get(from) ?? 0) + 1);
  return json({ ok: true }, 201);
}

export default {
  async fetch(request, env) {
    const { pathname, searchParams } = new URL(request.url);
    const [, root, id, verb, more] = pathname.split("/");
    if (root !== "reports" || more !== undefined || (id !== undefined && !/^\d{1,9}$/.test(id))) return no(404, "not found");
    const { method } = request;
    if (method === "POST" && id === undefined) return take(request, env);
    if (!(await hasKey(request, env))) return no(401, "the key is missing or wrong");

    if (method === "GET" && id === undefined) {
      const allParam = searchParams.get("all");
      const showAll = allParam !== null && allParam !== "0" && allParam.toLowerCase() !== "false";
      const cursorParam = searchParams.get("before") ?? searchParams.get("cursor");
      let before = null;
      if (cursorParam !== null) {
        if (!/^\d{1,9}$/.test(cursorParam)) return no(400, "before");
        before = Number(cursorParam);
      }
      const clauses = [];
      const binds = [];
      if (!showAll) clauses.push("handled_at IS NULL");
      const totalWhere = clauses.length ? `WHERE ${clauses.join(" AND ")}` : "";
      if (before !== null) {
        clauses.push("id < ?");
        binds.push(before);
      }
      const pageWhere = clauses.length ? `WHERE ${clauses.join(" AND ")}` : "";
      const { results } = await env.DB.prepare(
        `SELECT id, at, kind, substr(note, 1, 120) AS note, email <> '' AS wants_answer, handled_at, outcome
         FROM reports ${pageWhere} ORDER BY id DESC LIMIT 201`,
      ).bind(...binds).all();
      const hasMore = results.length > 200;
      const page = hasMore ? results.slice(0, 200) : results;
      const next_cursor = hasMore ? page[page.length - 1].id : null;
      const all = await env.DB.prepare(`SELECT count(*) AS n FROM reports ${totalWhere}`).first();
      return json({ reports: page, total: all.n, next_cursor });
    }
    if (method === "GET" && verb === undefined) {
      const r = await env.DB.prepare("SELECT * FROM reports WHERE id = ?").bind(id).first();
      return r ? json(r) : no(404, "no such report");
    }
    if (method === "POST" && verb === "handled") {
      const raw = await read(request);
      if (raw === null) return no(413, "too large");
      let outcome;
      try {
        ({ outcome } = JSON.parse(raw));
      } catch {
        return no(400, "not JSON");
      }
      if (typeof outcome !== "string" || !outcome.trim() || outcome.length > 2000) return no(400, "outcome");
      const done = await env.DB.prepare("UPDATE reports SET handled_at = strftime('%Y-%m-%dT%H:%M:%SZ', 'now'), outcome = ? WHERE id = ?").bind(outcome.trim(), id).run();
      return done.meta.changes ? json({ ok: true }) : no(404, "no such report");
    }
    if (method === "DELETE" && id !== undefined && verb === undefined) {
      const done = await env.DB.prepare("DELETE FROM reports WHERE id = ?").bind(id).run();
      return done.meta.changes ? json({ ok: true }) : no(404, "no such report");
    }
    return no(405, "not allowed");
  },

  async scheduled(_event, env) {
    await env.DB.prepare("DELETE FROM reports WHERE at < strftime('%Y-%m-%dT%H:%M:%SZ', 'now', ?)").bind(`-${KEEP_DAYS} days`).run();
  },
};
