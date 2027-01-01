// Prova completa su Windows: avvia DashboardPC.exe, sceglie un'app dalla finestra
// di configurazione e la comanda come farebbe il telefono.
// Uso: node run.mjs <DashboardPC.exe compilato con --features e2e>
// Scrive nel registro di sistema: pensato per le macchine temporanee della CI.
import assert from "node:assert/strict";
import { execFileSync, execSync, spawn } from "node:child_process";
import { createCipheriv, createECDH, hkdfSync } from "node:crypto";
import { createServer } from "node:http";
import { copyFileSync, mkdtempSync, readFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { chromium } from "playwright-core";
import WebSocket from "ws";

const exe = process.argv[2];
const appData = mkdtempSync(join(tmpdir(), "dashboard-"));
const env = { ...process.env, APPDATA: appData };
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

/** Prepara il finto Inventor e un finto editor che mostra i tasti ricevuti. */
function buildFakePrograms() {
  const inventor = join(appData, "Inventor.exe");
  const editor = join(appData, "Editor.exe");
  const csc = join(process.env.WINDIR, "Microsoft.NET", "Framework64", "v4.0.30319", "csc.exe");
  const source = join(import.meta.dirname, "FakeProgram.cs");
  execFileSync(csc, ["/nologo", "/target:winexe", `/out:${inventor}`, source], { stdio: "inherit" });
  copyFileSync(inventor, editor);
  const clsid = "{B6B5DC40-96E3-11D2-B774-0060B0F159EF}";
  for (const [key, value] of [["Inventor.Application\\CLSID", clsid], [`CLSID\\${clsid}`, "Prova"]]) {
    execFileSync("reg", ["add", `HKLM\\Software\\Classes\\${key}`, "/ve", "/d", value, "/f"]);
  }
  return { inventor, editor };
}

const fakes = buildFakePrograms();
const children = [];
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
  send({ type: "hello", version: 7, device: "prova", token: null });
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

  // --- Inventor: i pulsanti seguono l'ambiente ---
  const start = async (path, title) => {
    children.push(spawn(path));
    const opened = await until(title, () => last.windows.items.find((w) => w.title === title));
    send({ type: "activate", id: opened.id });
    await until(`${title} attivo`, () => last.windows.items.find((w) => w.id === opened.id)?.active);
    return () => last.windows.items.find((w) => w.id === opened.id)?.title;
  };
  const labels = () => last.panel?.panel?.buttons.map((b) => b.label) ?? [];
  const press = async (label) => {
    const button = await until(label, () => last.panel?.panel?.buttons.find((b) => b.label === label));
    send({ type: "press", id: button.id });
  };
  const inventorTitle = await start(fakes.inventor, "Inventor");
  await until("pannello della parte", () => last.panel?.panel?.title === "Inventor – Parte");
  await until("comandi inesistenti nascosti", () => !labels().includes("Foro"));
  assert.deepEqual(labels(), ["Nuovo schizzo", "Estrudi"]);
  await press("Estrudi");
  await until("estrusione", () => inventorTitle() === "ESTRUSIONE");
  const views = last.panel.panel.views.map((v) => v.id);
  assert.deepEqual(views, ["view/iso", "view/front", "view/top", "view/right", "view/fit"]);
  send({ type: "press", id: "view/front" });
  await until("vista frontale", () => inventorTitle() === "VISTA 10764");
  send({ type: "press", id: "view/fit" });
  await until("inquadra tutto", () => inventorTitle() === "VISTA -1");
  await press("Nuovo schizzo");
  await until("pannello dello schizzo", () => last.panel.panel.title === "Inventor – Schizzo");
  await press("Linea");
  await until("linea", () => inventorTitle() === "LINEA");

  await page.click("#tab-functions");
  await page.locator("#commands li").first().waitFor();
  assert.equal(await page.locator("#commands li").count(), 4);
  await press("Fine schizzo");
  await until("ritorno alla parte", () => last.panel.panel.title === "Inventor – Parte");

  // --- Un altro programma, con scorciatoie ---
  const editorTitle = await start(fakes.editor, "Editor");
  await until("nessun pannello", () => last.panel.panel === null);
  await page.selectOption("#profile", "add");
  await page.locator("#programs li").filter({ hasText: "Editor" }).getByRole("button").click();
  await page.fill("#key-label", "Prova tasti");
  await page.click("#key-keys");
  await page.keyboard.press("Control+Shift+KeyL");
  await page.click("#key-form button");
  await press("Prova tasti");
  await until("scorciatoia ricevuta", () => editorTitle() === "TASTI L, Shift, Control");

  // --- Calendari ---
  const stamp = (ms) => new Date(Date.now() + ms).toISOString().replace(/[-:]|\.\d+/g, "");
  const google = createServer((_, response) =>
    response.end(
      ["BEGIN:VCALENDAR", "X-WR-CALNAME:Prova", "BEGIN:VEVENT", "UID:1", `DTSTART:${stamp(3600e3)}`,
        `DTEND:${stamp(7200e3)}`, "SUMMARY:Riunione è qui", "END:VEVENT", "END:VCALENDAR"].join("\r\n"),
    ),
  );
  await new Promise((resolve) => google.listen(0, "127.0.0.1", resolve));
  await page.click("#tab-calendars");
  await page.fill("#calendar-address", `http://127.0.0.1:${google.address().port}/segreto.ics`);
  await page.click("#calendar-form button");
  await page.locator("#calendars li").filter({ hasText: "1 impegno" }).waitFor();
  await until("impegno sul telefono", () => last.calendar.calendar.events[0]?.title === "Riunione è qui");
  assert(Math.abs(last.calendar.now - Date.now()) < 60e3);
  console.log("fuso orario:", last.calendar.zone);
  google.close();
  const log = () => readFileSync(join(appData, "DashboardPC", "log.txt"), "utf8");
  assert(!log().includes("segreto"), "l'indirizzo non deve finire nel log");
  console.log("microfono e videocamera:", log().match(/.*(microfono|videocamera).*/g) ?? "nessun avviso");

  // --- Opzioni ---
  const autostart = () => {
    const key = "HKCU\\Software\\Microsoft\\Windows\\CurrentVersion\\Run";
    return execSync(`reg query ${key} /v DashboardPC 2>nul || ver>nul`, { encoding: "utf8" });
  };
  await page.click("#tab-options");
  await page.check("#autostart");
  await until("avvio con Windows", () => autostart().includes(`DashboardPC.exe" --background`));
  await page.uncheck("#autostart");
  await until("avvio disattivato", () => !autostart().includes("DashboardPC.exe"));

  assert.equal(last.wifi.info, null);
  await page.check("#wifi");
  const wifi = await until("dati del Wi-Fi", () => last.wifi.info);
  const wireless = new WebSocket(`wss://${wifi.hosts[0]}:${wifi.port}`, { rejectUnauthorized: false });
  await new Promise((resolve, reject) => wireless.once("open", resolve).once("error", reject));
  const found256 = wireless._socket.getPeerCertificate().fingerprint256.replaceAll(":", "").toLowerCase();
  assert.equal(found256, wifi.fingerprint);
  const answer = new Promise((r) => wireless.once("message", (data) => r(JSON.parse(data))));
  wireless.send(JSON.stringify({ type: "hello", version: 7, device: "prova", token: last.paired.token }));
  assert.equal((await answer).type, "ready");
  wireless.close();

  // Chiudere la finestra non chiude il programma; riavviarlo la riapre.
  const script = join(import.meta.dirname, "close-settings.ps1");
  execFileSync("powershell", ["-ExecutionPolicy", "Bypass", "-File", script, String(app.pid)], { stdio: "inherit" });
  await until("finestra chiusa", () => page.isClosed());
  await sleep(1000);
  assert.equal(app.exitCode, null, "il programma si è chiuso insieme alla finestra");
  const second = spawn(exe, [], { env, stdio: "inherit" });
  page = await settingsPage();
  await until("seconda copia terminata", () => second.exitCode !== null);
  await page.locator("#chosen li").first().waitFor();
  await until("stato collegato", async () => (await page.locator("#status").textContent()) === "Telefono collegato");

  console.log("colore di Windows:", last.theme?.accent, "- sfondo:", last.wallpaper?.image?.length ?? "assente");
  assert.match(last.theme.accent, /^#[0-9A-F]{6}$/);
  send({ type: "show_desktop" });
  const desktop = await until("desktop", () => last.windows.items.length && last.windows.items.every((w) => w.minimized));
  console.log("mostra desktop:", desktop, "finestre ridotte a icona");
  send({ type: "show_desktop" });
  await until("finestre riportate", () => last.windows.items.some((w) => !w.minimized));

  // --- Blocco, e sblocco vero con la password cifrata come fa il telefono ---
  const password = `Prova-${Date.now()}-è€`;
  // I moduli di PowerShell 7, che avvia la prova, non sono adatti a questa versione.
  const clean = Object.fromEntries(Object.entries(process.env).filter(([name]) => name.toLowerCase() !== "psmodulepath"));
  const powershell = (script) =>
    execFileSync("powershell", ["-NoProfile", "-Command", script], { encoding: "utf8", env: clean }).trim();
  powershell(`Set-LocalUser -Name $env:USERNAME -Password (ConvertTo-SecureString '${password}' -AsPlainText -Force)`);
  // Solo i server chiedono Ctrl+Alt+Canc prima dell'accesso.
  const policies = "HKLM\\SOFTWARE\\Microsoft\\Windows\\CurrentVersion\\Policies\\System";
  execFileSync("reg", ["add", policies, "/v", "DisableCAD", "/t", "REG_DWORD", "/d", "1", "/f"]);
  const sid = powershell("[Security.Principal.WindowsIdentity]::GetCurrent().User.Value");
  execFileSync(exe, ["--installa-sblocco", sid]);
  const pc = Buffer.from(await until("chiave per lo sblocco", () => last.unlock_key?.key), "base64");
  assert.equal(pc.length, 65);
  await page.locator("#unlock:checked").waitFor({ state: "attached" });

  const seal = (text, challenge) => {
    const phoneKey = createECDH("prime256v1");
    const phonePublic = phoneKey.generateKeys();
    const info = Buffer.concat([Buffer.from("DashboardPC sblocco v1"), pc, phonePublic]);
    const key = Buffer.from(hkdfSync("sha256", phoneKey.computeSecret(pc), challenge, info, 32));
    const plain = Buffer.alloc(512);
    plain.writeUInt16BE(Buffer.byteLength(text));
    plain.write(text, 2, "utf8");
    const cipher = createCipheriv("aes-256-gcm", key, Buffer.alloc(12));
    return Buffer.concat([Buffer.from([1]), phonePublic, cipher.update(plain), cipher.final(), cipher.getAuthTag()]);
  };
  const challenge = () =>
    until("schermata di blocco pronta", async () => {
      delete last.unlock_challenge;
      send({ type: "unlock_request" });
      return (await until("sfida", () => last.unlock_challenge)).challenge;
    });
  const trace = () => console.log("passi:", powershell("(Get-ItemProperty HKLM:\\SOFTWARE\\DashboardPC\\Sblocco).Traccia"));
  const lock = async () => {
    send({ type: "lock" });
    await until("PC bloccato", () => last.status.locked, 10000);
  };
  const attempt = async (text) => {
    delete last.unlock_failed;
    const message = seal(text, Buffer.from(await challenge(), "base64")).toString("base64");
    send({ type: "unlock", message });
  };
  const started = new Date().toISOString();
  // Gli accessi registrati da Windows: 4624 riuscito, 4625 fallito, 4801 sbloccato.
  const logons = () =>
    powershell(`Get-WinEvent -FilterHashtable @{LogName='Security';Id=4624,4625,4634,4647,4800,4801;StartTime=[datetime]'${started}'} |
      ForEach-Object { $x=([xml]$_.ToXml()).Event.EventData.Data; $v={param($n) ($x | Where-Object Name -eq $n).'#text'};
        "$($_.TimeCreated.ToString('HH:mm:ss')) $($_.Id) tipo $(& $v LogonType) $(& $v TargetUserName) $(& $v Status) $(& $v SubStatus)" }`);
  try {
    for (const time of ["primo", "secondo"]) {
      await lock();
      console.log("blocco del PC: riuscito");
      await attempt(password);
      await until(`${time} sblocco`, () => !last.status.locked);
      console.log(`${time} sblocco del PC: riuscito`);
      trace();
    }
    await lock();
    await attempt("sbagliata");
    await until("password errata", () => last.unlock_failed?.wrong_password);
    assert(last.status.locked);
    console.log("password errata: rifiutata");
    await attempt(password);
    await until("sblocco dopo una password errata", () => !last.status.locked);
    console.log("sblocco dopo una password errata: riuscito");
  } finally {
    trace();
    try {
      console.log(`accessi:\n${logons()}`);
    } catch (e) {
      console.log("accessi non letti:", e.message.slice(0, 300));
    }
  }
  assert(!log().includes(password), "la password non deve finire nel log");
  execFileSync(exe, ["--rimuovi-sblocco"]);
  await until("sblocco disattivato", () => last.unlock_key.key === null);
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
  for (const child of [app, ...children]) child.kill();
  process.exit(1);
} finally {
  for (const child of [app, ...children]) child.kill();
}
process.exit(0);
