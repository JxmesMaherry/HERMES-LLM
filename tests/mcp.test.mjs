import { test } from "node:test";
import assert from "node:assert/strict";
import { once } from "node:events";
import { request as httpRequest } from "node:http";
import { mkdtemp, mkdir, readdir, readFile, rm, symlink, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { fileURLToPath } from "node:url";
import { randomUUID } from "node:crypto";
import { Client } from "@modelcontextprotocol/sdk/client/index.js";
import { StdioClientTransport } from "@modelcontextprotocol/sdk/client/stdio.js";
import { generateKeyPair, SignJWT } from "jose";
import { openProjection } from "../apps/mcp/projection.mjs";
import { makeHttpApp, makeVerifier, READ_SCOPE, WRITE_SCOPE } from "../apps/mcp/server.mjs";

const executable = fileURLToPath(new URL("../apps/mcp/server.mjs", import.meta.url));

async function fixture(t) {
  const root = await mkdtemp(join(tmpdir(), "hermes-mcp-"));
  t.after(() => rm(root, { recursive: true, force: true }));
  const shared = join(root, "Approved");
  const catalogue = join(shared, "Published", "catalogue.json");
  const inbox = join(shared, "Inbox");
  await mkdir(join(shared, "Published"), { recursive: true });
  await mkdir(inbox);
  const item = { id: randomUUID(), title: "Public hearings", text: "Approved reference CERULEAN begins on Friday." };
  const privatePath = join(root, "confidential.txt");
  await writeFile(privatePath, "PRIVATE-DO-NOT-EXPOSE");
  const save = (items) => writeFile(catalogue, JSON.stringify({ version: 1, items }));
  await save([item]);
  return { shared, save, item, inbox, privatePath, catalogue };
}

test("stdio client can search, read, and suggest only through the approved projection", async (t) => {
  const f = await fixture(t);
  const client = new Client({ name: "test-client", version: "1.0.0" });
  const transport = new StdioClientTransport({
    command: process.execPath, args: [executable, "--approved-dir", f.shared, "--client", "Claude"],
  });
  await client.connect(transport);
  t.after(() => client.close());
  assert.equal((await client.listTools()).tools.length, 3);
  const call = (name, args) => client.callTool({ name, arguments: args });
  const search = await call("search_approved_archive", { query: "Find CERULEAN" });
  assert.equal(search.structuredContent.results[0].id, f.item.id);
  assert.deepEqual(
    (await call("search_approved_archive", { query: "PRIVATE-DO-NOT-EXPOSE" })).structuredContent.results,
    [],
  );
  assert.equal((await call("read_approved_passage", { id: f.item.id })).structuredContent.text, f.item.text);
  assert.equal((await call("read_approved_passage", { id: "../confidential.txt" })).isError, true);

  const accepted = await call("suggest_memory", {
    title: "Suggested preference", text: "Check the public notice first.", approved_source_ids: [f.item.id],
  });
  assert.equal(accepted.structuredContent.status, "pending_review");
  const [draft] = await readdir(f.inbox);
  assert.equal(JSON.parse(await readFile(join(f.inbox, draft), "utf8")).submitted_by, "Claude");
  await f.save([]);
  assert.equal((await call("read_approved_passage", { id: f.item.id })).isError, true);
  assert.equal((await call("suggest_memory", {
    title: "Old reference", text: "Reference removed", approved_source_ids: [f.item.id],
  })).isError, true);
});

test("projection refuses a symbolic link where the approved catalogue belongs", async (t) => {
  const f = await fixture(t);
  await rm(f.catalogue);
  await symlink(f.privatePath, f.catalogue);
  await assert.rejects(openProjection(f.shared));
});

test("HTTP requires an authorized owner token and provides only its granted tools", async (t) => {
  const f = await fixture(t);
  const projection = await openProjection(f.shared);
  const resource = "https://hermes.example.test/mcp";
  const issuer = "https://identity.example.test";
  const subject = "archive-owner";
  const { privateKey, publicKey } = await generateKeyPair("ES256");
  const verify = makeVerifier({ resource, issuer, subject }, publicKey);
  const listener = makeHttpApp(projection, { resource, issuer, verify, port: 17739 }).listen(0, "127.0.0.1");
  t.after(() => listener.close());
  await once(listener, "listening");
  const local = `http://127.0.0.1:${listener.address().port}`;
  const sign = (scope, who = subject, audience = resource) =>
    new SignJWT({ scope }).setProtectedHeader({ alg: "ES256" })
      .setIssuer(issuer).setAudience(audience).setSubject(who).setExpirationTime("5m").sign(privateKey);
  const send = (path, method, headers, body) => new Promise((resolve, reject) => {
    const request = httpRequest(local + path, { method, headers: { Host: "hermes.example.test", ...headers } }, (response) => {
      const chunks = [];
      response.on("data", (chunk) => chunks.push(chunk));
      response.on("end", () => resolve(new Response(Buffer.concat(chunks), {
        status: response.statusCode, headers: response.headers,
      })));
      response.on("error", reject);
    });
    request.on("error", reject);
    request.end(body);
  });
  const request = (body, token, extra = {}) => {
    const serialized = JSON.stringify(body);
    return send("/mcp", "POST", {
      "Content-Type": "application/json", "Content-Length": Buffer.byteLength(serialized),
      Accept: "application/json, text/event-stream",
      ...(token ? { Authorization: `Bearer ${token}` } : {}), ...extra,
    }, serialized);
  };
  const list = { jsonrpc: "2.0", id: 1, method: "tools/list", params: {} };
  assert.equal((await request(list)).status, 401);
  assert.equal((await request(list, await sign(READ_SCOPE, "different-user"))).status, 401);
  assert.equal((await request(list, await sign(READ_SCOPE, subject, "https://wrong.example.test/mcp"))).status, 401);
  assert.equal((await request(list, await sign("unknown"))).status, 401);
  assert.equal((await request(list, await sign(READ_SCOPE), { Origin: "https://unexpected.example.test" })).status, 403);
  const challenge = await request(list);
  assert.match(challenge.headers.get("www-authenticate"), /oauth-protected-resource\/mcp/);
  const metadata = await send("/.well-known/oauth-protected-resource/mcp", "GET", {});
  assert.equal((await metadata.json()).resource, resource);
  const read = await (await request(list, await sign(READ_SCOPE))).json();
  assert.deepEqual(read.result.tools.map(({ name }) => name), ["search_approved_archive", "read_approved_passage"]);
  const write = await (await request(list, await sign(WRITE_SCOPE))).json();
  assert.deepEqual(write.result.tools.map(({ name }) => name), ["suggest_memory"]);
  const both = await (await request(list, await sign(`${READ_SCOPE} ${WRITE_SCOPE}`))).json();
  assert.equal(both.result.tools.length, 3);
  const invoke = (name, args) => ({ jsonrpc: "2.0", id: 2, method: "tools/call", params: { name, arguments: args } });
  const readCall = invoke("read_approved_passage", { id: f.item.id });
  const permitted = await (await request(readCall, await sign(READ_SCOPE))).json();
  assert.equal(permitted.result.structuredContent.text, f.item.text);
  const forbidden = await (await request(readCall, await sign(WRITE_SCOPE))).json();
  assert.equal(forbidden.result?.isError ?? Boolean(forbidden.error), true);

});
