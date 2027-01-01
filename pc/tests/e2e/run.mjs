// Prova completa su Windows: avvia DashboardPC.exe, sceglie un'app dalla finestra
// di configurazione e la comanda come farebbe il telefono.
// Uso: node run.mjs <percorso di DashboardPC.exe>
import assert from "node:assert/strict";
import { execSync, spawn } from "node:child_process";
import { mkdtempSync, readFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { chromium } from "playwright-core";
import WebSocket from "ws";

const exe = process.argv[2];
const appData = mkdtempSync(join(tmpdir(), "dashboard-"));
const env = {
  ...process.env,
  APPDATA: appData,
  WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS: "--remote-debugging-port=9333",
};
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

async function until(what, check, ms = 30000) {
  const end = Date.now() + ms;
  let error;
  while (Date.now() < end) {
    try {
      const value = await check();
      if (value) return value;
    } catch (e) {
      error = e;
    }
    await sleep(100);
  }
  throw new Error(`tempo scaduto: ${what} ${error ?? ""}`);
}

const settingsPage = () =>
  until("finestra di configurazione", async () => {
    const browser = await chromium.connectOverCDP("http://127.0.0.1:9333");
    const page = browser.contexts().flatMap((c) => c.pages()).find((p) => p.url().includes("tauri"));
    if (!page) await browser.close();
    return page;
  });

const app = spawn(exe, [], { env, stdio: "inherit" });
try {
  // Al primo avvio la configurazione si apre da sola.
  let page = await settingsPage();
  await page.locator("#all li").first().waitFor();
  const names = await page.locator("#all .name").allTextContents();
  console.log(`${names.length} app nel menu Start:`, names.join(", "));
  const name = ["Character Map", "Notepad", "Paint", "WordPad"].find((n) => names.includes(n));
  assert(name, "nessuna app di prova disponibile");
  console.log("app di prova:", name);

  await page.fill("#search", name);
  const found = page.locator("#all li").filter({ has: page.getByText(name, { exact: true }) });
  await found.locator("img").waitFor();
  await found.getByRole("button").click();
  assert.equal(await page.locator("#chosen .name").textContent(), name);
  const config = () => JSON.parse(readFileSync(join(appData, "DashboardPC", "config.json"), "utf8"));
  const id = (await until("salvataggio", () => config().favorites))[0].id;

  // Abbinamento, leggendo il codice dalla finestra.
  const phone = new WebSocket("ws://127.0.0.1:38917");
  const last = {};
  phone.on("message", (data) => {
    const message = JSON.parse(data);
    last[message.type] = message;
    if (message.type !== "icon") console.log("<-", JSON.stringify(message).slice(0, 400));
  });
  const send = (message) => phone.send(JSON.stringify(message));
  await new Promise((r) => phone.once("open", r));
  send({ type: "hello", version: 2, device: "prova", token: null });
  const code = await until("codice", async () =>
    (await page.locator("#status").textContent()).match(/(\d{3}) (\d{3})/)?.slice(1).join(""),
  );
  send({ type: "pair", code });

  const favorite = () => last.favorites?.items.find((f) => f.id === id);
  await until("preferita sul telefono", () => favorite());
  assert(favorite().icon, "icona mancante");
  assert.equal(favorite().open, false);

  const count = () => last.windows.items.length;
  const before = count();
  send({ type: "open", id, new_window: false });
  await until("app avviata", () => favorite().open && count() === before + 1);
  const window = last.windows.items.at(-1);

  send({ type: "minimize", id: window.id });
  await until("minimizzata", () => !favorite().active && last.windows.items.at(-1).minimized);
  send({ type: "open", id, new_window: false });
  await until("riportata in primo piano", () => favorite().active);
  assert.equal(count(), before + 1, "non deve avviare una seconda copia");

  send({ type: "open", id, new_window: true });
  await until("nuova finestra", () => count() === before + 2);
  for (const w of last.windows.items.slice(before)) send({ type: "close", id: w.id });
  await until("app chiusa", () => !favorite().open);

  send({ type: "open", id: "inesistente", new_window: false });
  await until("rifiuto delle app non scelte", () => last.error);

  // Chiudere la finestra non chiude il programma; riavviarlo la riapre.
  await page.close();
  await sleep(1500);
  assert.equal(app.exitCode, null, "il programma si è chiuso insieme alla finestra");
  const second = spawn(exe, [], { env, stdio: "inherit" });
  page = await settingsPage();
  await until("seconda copia terminata", () => second.exitCode !== null);
  await page.locator("#chosen li").first().waitFor();
  await until("stato collegato", async () => (await page.locator("#status").textContent()) === "Telefono collegato");
  console.log("OK");
} catch (error) {
  console.error(error);
  const show = (what, read) => {
    try {
      console.error(`--- ${what}\n${read()}`);
    } catch (e) {
      console.error(`--- ${what}: ${e.message}`);
    }
  };
  show("codice di uscita", () => app.exitCode);
  show("log", () => readFileSync(join(appData, "DashboardPC", "log.txt"), "utf8"));
  show("finestre", () =>
    execSync(`powershell -Command "Get-Process | ? MainWindowTitle | select Name,MainWindowTitle | ft -auto | out-string -width 200"`, { encoding: "utf8" }),
  );
  show("WebView2", () =>
    execSync(
      `powershell -Command "Get-CimInstance Win32_Process -Filter \\"Name='msedgewebview2.exe'\\" | select -expand CommandLine"`,
      { encoding: "utf8" },
    ),
  );
  app.kill();
  process.exit(1);
} finally {
  app.kill();
}
process.exit(0);
