"use strict";

const INVENTOR = "inventor.exe";
const MAX_COMMANDS = 200;

let profiles = [];
let profileIndex = 0;
let contextIndex = 0;
let commands = null;
let icons = {};

const profile = () => profiles[profileIndex];
const context = () => profile()?.contexts[contextIndex];

/** Applica una modifica a una copia dei profili e la salva. */
async function editProfiles(change) {
  const previous = profiles;
  profiles = structuredClone(profiles);
  change();
  renderFunctions();
  try {
    await invoke("set_profiles", { profiles });
    showError(null);
    return true;
  } catch (error) {
    profiles = previous;
    profileIndex = Math.min(profileIndex, Math.max(0, profiles.length - 1));
    renderFunctions();
    showError(error);
    return false;
  }
}

function drawIcon(key) {
  const svg = document.createElementNS("http://www.w3.org/2000/svg", "svg");
  svg.setAttribute("viewBox", "0 0 24 24");
  svg.setAttribute("aria-hidden", "true");
  const path = document.createElementNS("http://www.w3.org/2000/svg", "path");
  path.setAttribute("d", icons[key] ?? icons.star);
  svg.append(path);
  return svg;
}

function renderFunctions() {
  const options = profiles.map((p, i) => new Option(p.name, i, false, i === profileIndex));
  $("profile").replaceChildren(...options, new Option("Aggiungi programma…", "add"));
  $("profile").value = profile() ? profileIndex : "add";
  const contexts = profile()?.contexts ?? [];
  $("context").replaceChildren(...contexts.map((c, i) => new Option(c.name, i, false, i === contextIndex)));
  $("context").hidden = contexts.length < 2;
  for (const id of ["reset", "remove-profile"]) $(id).hidden = !profile();

  const list = context()?.buttons ?? [];
  fill($("buttons"), list.map(buttonRow));
  $("no-buttons").hidden = list.length > 0 || !profile();
  const isInventor = profile()?.exe === INVENTOR;
  $("inventor-panel").hidden = !isInventor;
  $("keys-panel").hidden = isInventor || !profile();
  if (isInventor) renderCommands();
}

function buttonRow(item, index) {
  const li = element("li");
  li.tabIndex = 0;
  li.draggable = true;
  const icon = button("", `Cambia l'icona di ${item.label}`, () =>
    chooseIcon((key) => editProfiles(() => (context().buttons[index].icon = key))));
  icon.className = "icon";
  icon.append(drawIcon(item.icon));
  const label = element("input", "name");
  label.value = item.label;
  label.maxLength = 40;
  label.setAttribute("aria-label", "Nome del pulsante");
  // Dentro una riga trascinabile non si potrebbe selezionare il testo.
  label.addEventListener("focus", () => (li.draggable = false));
  label.addEventListener("blur", () => (li.draggable = true));
  label.addEventListener("change", () => {
    const text = label.value.trim();
    if (text) editProfiles(() => (context().buttons[index].label = text));
    else label.value = item.label;
  });
  const detail = element("span", "detail", item.action.type === "keys" ? showKeys(item.action.keys) : "");
  const remove = button("Togli", `Togli ${item.label}`, () =>
    editProfiles(() => context().buttons.splice(index, 1)));
  li.append(icon, label, detail, remove);
  return li;
}

makeSortable($("buttons"), (order) =>
  editProfiles(() => (context().buttons = order.map((i) => context().buttons[i]))));

$("profile").addEventListener("change", async () => {
  if ($("profile").value === "add") {
    renderFunctions();
    chooseProgram().catch(showError);
    return;
  }
  profileIndex = Number($("profile").value);
  contextIndex = 0;
  renderFunctions();
});
$("context").addEventListener("change", () => {
  contextIndex = Number($("context").value);
  $("buttons").scrollTop = 0;
  renderFunctions();
});

async function chooseProgram() {
  const known = new Set(profiles.map((p) => p.exe));
  const programs = (await invoke("open_programs")).filter((p) => !known.has(p.exe));
  $("programs").replaceChildren(...programs.map((program) => {
    const li = element("li");
    const choose = button("Scegli", `Scegli ${program.name}`, async () => {
      $("program-dialog").close();
      const created = await invoke("new_profile", program);
      await editProfiles(() => {
        profiles.push(created);
        profileIndex = profiles.length - 1;
        contextIndex = 0;
      });
    });
    li.append(element("span", "name", program.name), choose);
    return li;
  }));
  $("program-dialog").showModal();
}

/** Chiede una seconda pressione prima di perdere le personalizzazioni. */
function confirmTwice(node, question, action) {
  const text = node.textContent;
  let timer = null;
  const restore = () => {
    clearTimeout(timer);
    timer = null;
    node.textContent = text;
  };
  node.addEventListener("click", () => {
    if (timer) {
      restore();
      action();
    } else {
      node.textContent = question;
      timer = setTimeout(restore, 4000);
    }
  });
}

confirmTwice($("reset"), "Conferma ripristino", async () => {
  const fresh = await invoke("new_profile", { name: profile().name, exe: profile().exe });
  editProfiles(() => (profiles[profileIndex] = fresh));
});
confirmTwice($("remove-profile"), "Conferma eliminazione", () =>
  editProfiles(() => {
    profiles.splice(profileIndex, 1);
    profileIndex = contextIndex = 0;
  }));

function chooseIcon(onChoose) {
  $("icons").replaceChildren(...Object.keys(icons).map((key) => {
    const choice = button("", key, () => {
      $("icon-dialog").close();
      onChoose(key);
    });
    choice.className = "icon";
    choice.append(drawIcon(key));
    return choice;
  }));
  $("icon-dialog").showModal();
}

// --- Inventor ---

async function loadCommands() {
  $("commands-note").textContent = "Lettura dei comandi da Inventor…";
  try {
    commands = (await invoke("inventor_commands")).filter((c) => c.name.trim());
    commands.sort((a, b) => a.name.localeCompare(b.name));
  } catch (error) {
    $("commands-note").replaceChildren(`${error}. `, button("Riprova", "Riprova a leggere i comandi", loadCommands));
    return;
  }
  renderCommands();
}

function renderCommands() {
  if (!commands) return;
  const found = commands.filter((c) => matches($("command-search").value, c.name, c.id));
  fill($("commands"), found.slice(0, MAX_COMMANDS).map((command) => {
    const li = element("li");
    const name = element("span", "name", command.name);
    // Il nome interno distingue i comandi omonimi di ambienti diversi.
    name.append(element("small", "", command.id));
    const add = button("Aggiungi", `Aggiungi ${command.name}`, () =>
      editProfiles(() => context().buttons.push({
        label: command.name.slice(0, 40),
        icon: "star",
        action: { type: "inventor", commands: [command.id] },
      })));
    li.append(name, add);
    return li;
  }));
  $("commands-note").textContent = found.length
    ? found.length > MAX_COMMANDS ? `Mostrati ${MAX_COMMANDS} di ${found.length}: restringi la ricerca.` : ""
    : "Nessun comando corrisponde alla ricerca.";
}

$("command-search").addEventListener("input", () => {
  $("commands").scrollTop = 0;
  renderCommands();
});

// --- Scorciatoie ---

const KEY_NAMES = {
  " ": "Space", Escape: "Esc", "+": "Plus",
  ArrowUp: "Up", ArrowDown: "Down", ArrowLeft: "Left", ArrowRight: "Right",
};
const SHOWN_NAMES = {
  Space: "Spazio", Enter: "Invio", Delete: "Canc", Insert: "Ins", End: "Fine", PageUp: "Pag↑", PageDown: "Pag↓",
  Up: "↑", Down: "↓", Left: "←", Right: "→", Shift: "Maiusc", Plus: "+",
};

const showKeys = (keys) => keys.split(" ")
  .map((chord) => chord.split("+").map((k) => SHOWN_NAMES[k] ?? k).join("+")).join("  ");

/** Dall'evento alla forma capita dal programma, per esempio "Ctrl+Shift+S". */
function chordOf(e) {
  if (["Control", "Shift", "Alt", "Meta", "AltGraph", "Dead", "CapsLock"].includes(e.key)) return null;
  // `code` indica il tasto fisico: con Maiusc premuto "1" resta "1" e non "!".
  const physical = /^(?:Key|Digit)(.)$/.exec(e.code)?.[1];
  const key = physical ?? KEY_NAMES[e.key] ?? (e.key.length === 1 ? e.key.toUpperCase() : e.key);
  const modifiers = [e.ctrlKey && "Ctrl", e.altKey && "Alt", e.shiftKey && "Shift", e.metaKey && "Win"];
  return [...modifiers.filter(Boolean), key].join("+");
}

$("key-keys").addEventListener("keydown", (e) => {
  // Tab da solo serve per spostarsi nella pagina.
  if (e.key === "Tab" && !e.ctrlKey && !e.altKey) return;
  e.preventDefault();
  const chord = chordOf(e);
  if (!chord) return;
  $("key-keys").dataset.keys = chord;
  $("key-keys").value = showKeys(chord);
});

$("key-form").addEventListener("submit", async (e) => {
  e.preventDefault();
  const label = $("key-label").value.trim();
  const keys = $("key-keys").dataset.keys;
  if (!label || !keys) {
    (label ? $("key-keys") : $("key-label")).focus();
    return;
  }
  const saved = await editProfiles(() =>
    context().buttons.push({ label, icon: "star", action: { type: "keys", keys } }));
  if (!saved) return;
  $("key-form").reset();
  delete $("key-keys").dataset.keys;
  $("key-label").focus();
});

async function startFunctions() {
  [profiles, icons] = await Promise.all([invoke("get_profiles"), fetch("icons.json").then((r) => r.json())]);
  renderFunctions();
}
