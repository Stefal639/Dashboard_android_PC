"use strict";

const TABS = ["apps", "functions", "calendars", "options"];

function openTab(name) {
  for (const tab of TABS) {
    $(`tab-${tab}`).setAttribute("aria-selected", tab === name);
    $(`tab-${tab}`).tabIndex = tab === name ? 0 : -1;
    $(`page-${tab}`).hidden = tab !== name;
  }
  if (name === "calendars") refreshCalendars().catch(showError);
  if (name === "functions" && !commands && profile()?.exe === INVENTOR) loadCommands();
}

for (const tab of TABS) {
  $(`tab-${tab}`).addEventListener("click", () => openTab(tab));
  $(`tab-${tab}`).addEventListener("keydown", (e) => {
    const step = { ArrowLeft: -1, ArrowRight: 1 }[e.key];
    if (!step) return;
    const next = TABS[(TABS.indexOf(tab) + step + TABS.length) % TABS.length];
    openTab(next);
    $(`tab-${next}`).focus();
  });
}

/** Opzioni che chiedono il consenso dell'amministratore. */
const ADMIN = ["unlock"];
let switching = false;
for (const option of ["autostart", "wifi", "unlock"]) {
  $(option).addEventListener("change", async () => {
    // Mentre Windows chiede il consenso la casella non deve tornare indietro.
    if (ADMIN.includes(option)) switching = true;
    $(option).disabled = true;
    try {
      await invoke(`set_${option}`, { enabled: $(option).checked });
      showError(null);
    } catch (error) {
      showError(error);
    }
    $(option).disabled = false;
    if (ADMIN.includes(option)) switching = false;
    refresh().catch(showError);
  });
}

$("clean-camera").addEventListener("click", async () => {
  $("clean-camera").disabled = true;
  await invoke("clean_camera").then(() => showError(null), showError);
  $("clean-camera").disabled = false;
  refresh().catch(showError);
});

$("show-log").addEventListener("click", () => invoke("show_log").then(() => showError(null), showError));

confirmTwice($("forget"), "Conferma", () =>
  invoke("forget_devices").then(() => showError(null), showError));

async function refresh() {
  const state = await invoke("get_state");
  if (!$("page-calendars").hidden) await refreshCalendars();
  const status = $("status");
  const code = state.code && `Codice di abbinamento: ${state.code.slice(0, 3)} ${state.code.slice(3)}`;
  const text = code || state.status;
  // Si riscrive solo se cambia, per non farlo rileggere agli screen reader.
  if (status.textContent !== text) status.textContent = text;
  status.className = code ? "code" : state.connected ? "connected" : "";
  $("autostart").checked = state.autostart;
  $("camera-cleanup").hidden = !state.camera_cleanup;
  $("wifi").checked = state.wifi;
  if (!switching) for (const option of ADMIN) $(option).checked = state[option];
  $("wifi-address").textContent = state.wifi_address ? `Attivo all'indirizzo ${state.wifi_address}` : "";
  return state;
}

async function start() {
  const state = await refresh();
  setInterval(() => refresh().catch(showError), 1000);
  await Promise.all([startApps(state.favorites), startFunctions()]);
}

start().catch(showError);
