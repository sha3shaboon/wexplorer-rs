// wexplorer Downloads: hands the browser's downloads to wexplorer's
// download manager (wex-downloads.exe) through native messaging.
//
// Each new http(s) download is paused and offered to the download
// manager. If it takes it, the browser's copy is cancelled and taken off
// the browser's list; otherwise (it isn't installed, the hand-off is off
// in its settings, the site is excluded) the download goes on in the
// browser as if nothing happened. Private windows are left alone.
//
// What goes to the download manager: the link, the page it came from,
// the name and type the browser chose, the size, the site's cookies (so
// downloads that need a sign-in work) and the browser's user agent. The
// download manager keeps the cookies in memory only.

const HOST = "com.wexplorer.downloads";
const api = globalThis.browser ?? globalThis.chrome;

// Downloads we let through: don't offer them again when they resume.
const passed = new Set();

function fetchable(url) {
  return /^https?:\/\//i.test(url || "");
}

async function cookieHeader(url) {
  try {
    const all = await api.cookies.getAll({ url });
    return all.map((c) => `${c.name}=${c.value}`).join("; ");
  } catch (_) {
    return "";
  }
}

async function offer(item) {
  const url = item.finalUrl || item.url;
  const message = {
    type: "download",
    url,
    referrer: item.referrer || "",
    filename: item.filename || "",
    mime: item.mime || "",
    size: item.totalBytes > 0 ? item.totalBytes : null,
    cookies: await cookieHeader(url),
    userAgent: navigator.userAgent,
  };
  try {
    return await api.runtime.sendNativeMessage(HOST, message);
  } catch (_) {
    // Not installed, or the host failed: the browser keeps it.
    return null;
  }
}

api.downloads.onCreated.addListener(async (item) => {
  const url = item.finalUrl || item.url;
  if (!fetchable(url) || item.incognito || item.state !== "in_progress" || passed.has(item.id)) {
    return;
  }
  try {
    await api.downloads.pause(item.id);
  } catch (_) {
    // Already finished (a tiny file): nothing to hand over.
    return;
  }
  const reply = await offer(item);
  if (reply && reply.ok) {
    try {
      await api.downloads.cancel(item.id);
    } catch (_) {}
    try {
      await api.downloads.erase({ id: item.id });
    } catch (_) {}
    return;
  }
  passed.add(item.id);
  try {
    await api.downloads.resume(item.id);
  } catch (_) {}
});

api.downloads.onErased.addListener((id) => passed.delete(id));
