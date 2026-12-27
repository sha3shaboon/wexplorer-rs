// The extension against a stand-in browser API: run with `node extension/test/background.test.js`.
const fs = require("fs");
const vm = require("vm");
const src = fs.readFileSync(require("path").join(__dirname, "..", "background.js"), "utf8");
function run(reply) {
  const calls = [];
  let listener;
  const chrome = {
    downloads: {
      onCreated: { addListener: (f) => (listener = f) },
      onErased: { addListener: () => {} },
      pause: async (id) => calls.push(["pause", id]),
      resume: async (id) => calls.push(["resume", id]),
      cancel: async (id) => calls.push(["cancel", id]),
      erase: async (q) => calls.push(["erase", q.id]),
    },
    cookies: { getAll: async ({ url }) => [{ name: "a", value: "1" }, { name: "b", value: "2" }] },
    runtime: {
      sendNativeMessage: async (host, msg) => {
        calls.push(["send", host, msg]);
        if (reply instanceof Error) throw reply;
        return reply;
      },
    },
  };
  const ctx = { chrome, navigator: { userAgent: "UA" }, globalThis: null };
  ctx.globalThis = ctx;
  vm.runInNewContext(src, ctx);
  return { calls, fire: (item) => listener(item) };
}
const assert = require("assert");
(async () => {
  const item = { id: 7, url: "https://x.test/f.zip", finalUrl: "https://x.test/f.zip", referrer: "https://x.test/", filename: "", mime: "application/zip", totalBytes: 100, state: "in_progress", incognito: false };
  let t = run({ ok: true });
  await t.fire(item);
  assert.deepStrictEqual(t.calls.map((c) => c[0]), ["pause", "send", "cancel", "erase"]);
  const msg = t.calls[1][2];
  assert.strictEqual(t.calls[1][1], "com.wexplorer.downloads");
  assert.strictEqual(msg.cookies, "a=1; b=2");
  assert.strictEqual(msg.userAgent, "UA");
  assert.strictEqual(msg.size, 100);
  t = run({ ok: false, reason: "excluded" });
  await t.fire(item);
  assert.deepStrictEqual(t.calls.map((c) => c[0]), ["pause", "send", "resume"]);
  await t.fire(item); // resumed: not offered again
  assert.strictEqual(t.calls.length, 3);
  t = run(new Error("no host"));
  await t.fire(item);
  assert.deepStrictEqual(t.calls.map((c) => c[0]), ["pause", "send", "resume"]);
  t = run({ ok: true });
  await t.fire({ ...item, incognito: true });
  await t.fire({ ...item, id: 8, url: "blob:https://x/1", finalUrl: "blob:https://x/1" });
  await t.fire({ ...item, id: 9, totalBytes: -1 });
  assert.strictEqual(t.calls.filter((c) => c[0] === "send").length, 1);
  assert.strictEqual(t.calls.find((c) => c[0] === "send")[2].size, null);
  console.log("extension: all checks passed");
})().catch((e) => { console.error(e); process.exit(1); });
