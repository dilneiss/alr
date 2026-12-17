#!/usr/bin/env node
// End-to-end deploy smoke test: signs in with the container password and
// starts every Kit JEV app through the same-origin proxy, then stops it.

const base = process.env.ALR_SMOKE_BASE_URL || "http://127.0.0.1:3000";
const password = (process.env.ALR_PLAYGROUND_PASSWORD || "").trim();
const sleep = (ms) => new Promise((resolve) => setTimeout(resolve, ms));

async function waitForHealth() {
  let last = "no response";
  for (let attempt = 0; attempt < 60; attempt++) {
    try {
      const res = await fetch(`${base}/health`);
      if (res.ok) return;
      last = `HTTP ${res.status}`;
    } catch (err) {
      last = String(err);
    }
    await sleep(1000);
  }
  throw new Error(`health check failed: ${last}`);
}

await waitForHealth();

const headers = { "content-type": "application/json" };
let cookie = "";
if (password) {
  const login = await fetch(`${base}/api/auth/login`, {
    method: "POST",
    headers,
    body: JSON.stringify({ password }),
  });
  if (!login.ok) throw new Error(`login failed: HTTP ${login.status}`);
  const values =
    typeof login.headers.getSetCookie === "function"
      ? login.headers.getSetCookie()
      : [login.headers.get("set-cookie") || ""];
  cookie = values
    .map((value) => value.split(";")[0])
    .filter(Boolean)
    .join("; ");
  if (!cookie) throw new Error("login returned no session cookie");
}
const authHeaders = cookie ? { ...headers, cookie } : headers;
const getHeaders = cookie ? { cookie } : {};

const catalogRes = await fetch(`${base}/api/v1/kit/catalog`, {
  headers: getHeaders,
});
if (!catalogRes.ok) {
  throw new Error(`catalog failed: HTTP ${catalogRes.status}`);
}
const catalog = await catalogRes.json();
const apps = Array.isArray(catalog.apps) ? catalog.apps : [];
if (apps.length === 0) throw new Error("catalog returned no apps");

const failures = [];
for (const app of apps) {
  const id = String(app.id);
  try {
    const startRes = await fetch(
      `${base}/api/v1/kit/work/${encodeURIComponent(id)}/start`,
      {
        method: "POST",
        headers: authHeaders,
        body: "{}",
      },
    );
    const data = await startRes.json();
    if (!startRes.ok || !data.ok) {
      failures.push(
        `${id}: start HTTP ${startRes.status} ${data.error || JSON.stringify(data)}`,
      );
      continue;
    }
    const proxyPath = data.proxy_url || data.url;
    const proxyUrl = new URL(proxyPath, base).toString();
    const pageRes = await fetch(proxyUrl, { headers: getHeaders });
    const body = await pageRes.text();
    if (!pageRes.ok || body.length === 0) {
      failures.push(
        `${id}: proxy HTTP ${pageRes.status}, bytes=${body.length}`,
      );
    } else {
      console.log(
        `ok ${id}: proxy ${pageRes.status}, ${body.length} bytes, url=${data.url}`,
      );
    }
  } catch (err) {
    failures.push(`${id}: ${err instanceof Error ? err.message : String(err)}`);
  } finally {
    try {
      await fetch(`${base}/api/v1/kit/work/${encodeURIComponent(id)}/stop`, {
        method: "POST",
        headers: authHeaders,
        body: "{}",
      });
    } catch (_) {}
  }
}

if (failures.length > 0) {
  console.error(`Kit JEV smoke failed for ${failures.length}/${apps.length} apps:`);
  for (const failure of failures) console.error(`  ${failure}`);
  process.exit(1);
}
console.log(`Kit JEV smoke passed for ${apps.length}/${apps.length} apps.`);
