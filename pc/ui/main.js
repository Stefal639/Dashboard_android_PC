"use strict";

const { invoke } = window.__TAURI__.core;
const $ = (id) => document.getElementById(id);

let favorites = [];
let apps = [];
const icons = new Map();

function showError(error) {
  $("error").textContent = error ? `Operazione non riuscita: ${error}` : "";
  $("error").hidden = !error;
}

/** L'icona si chiede solo quando la riga diventa visibile. */
const visible = new IntersectionObserver((entries) => {
  for (const { isIntersecting, target } of entries) {
    if (!isIntersecting) continue;
    visible.unobserve(target);
    const id = target.dataset.id;
    if (!icons.has(id)) icons.set(id, invoke("app_icon", { id }).catch(() => null));
    icons.get(id).then((png) => {
      if (!png) return;
      const img = document.createElement("img");
      img.src = `data:image/png;base64,${png}`;
      img.alt = "";
      img.draggable = false;
      target.querySelector(".noicon")?.replaceWith(img);
    });
  }
});

function row(app, label, describe, onClick) {
  const li = document.createElement("li");
  li.dataset.id = app.id;
  const icon = document.createElement("span");
  icon.className = "noicon";
  const name = document.createElement("span");
  name.className = "name";
  name.textContent = name.title = app.name;
  const button = document.createElement("button");
  button.textContent = label;
  button.setAttribute("aria-label", describe);
  button.addEventListener("click", onClick);
  li.append(icon, name, button);
  visible.observe(li);
  return li;
}

async function save(next) {
  const previous = favorites;
  favorites = next;
  render();
  try {
    await invoke("set_favorites", { favorites });
    showError(null);
  } catch (error) {
    favorites = previous;
    render();
    showError(error);
  }
}

function moved(from, to) {
  const next = [...favorites];
  next.splice(to, 0, ...next.splice(from, 1));
  return next;
}

function render() {
  renderChosen();
  renderAll();
}

function renderChosen() {
  const list = $("chosen");
  const scroll = list.scrollTop;
  list.replaceChildren(
    ...favorites.map((app, index) => {
      const li = row(app, "Togli", `Togli ${app.name}`, () => save(favorites.filter((f) => f.id !== app.id)));
      li.tabIndex = 0;
      li.draggable = true;
      li.addEventListener("dragstart", (e) => {
        e.dataTransfer.effectAllowed = "move";
        e.dataTransfer.setData("text/plain", app.name);
        li.classList.add("dragging");
      });
      li.addEventListener("dragend", finishDrag);
      li.addEventListener("keydown", async (e) => {
        const to = index + { ArrowUp: -1, ArrowDown: 1 }[e.key];
        if (!e.altKey || !(to >= 0 && to < favorites.length)) return;
        e.preventDefault();
        save(moved(index, to));
        list.children[to].focus();
      });
      return li;
    }),
  );
  list.scrollTop = scroll;
  $("empty").hidden = favorites.length > 0;
}

/** Durante il trascinamento si spostano le righe; al rilascio si salva l'ordine. */
$("chosen").addEventListener("dragover", (e) => {
  const dragging = document.querySelector(".dragging");
  if (!dragging) return;
  e.preventDefault();
  const next = [...$("chosen").children].find((li) => {
    const box = li.getBoundingClientRect();
    return li !== dragging && e.clientY < box.top + box.height / 2;
  });
  if (next !== (dragging.nextElementSibling ?? undefined)) $("chosen").insertBefore(dragging, next ?? null);
});
$("chosen").addEventListener("drop", (e) => e.preventDefault());

function finishDrag() {
  const order = [...$("chosen").children].map((li) => li.dataset.id);
  const next = order.map((id) => favorites.find((f) => f.id === id));
  if (next.some((f, i) => f !== favorites[i])) save(next);
  else renderChosen();
}

function renderAll() {
  const words = $("search").value.toLowerCase().split(/\s+/).filter(Boolean);
  const chosen = new Set(favorites.map((f) => f.id));
  const found = apps.filter((a) => words.every((w) => a.name.toLowerCase().includes(w)));
  const list = $("all");
  const scroll = list.scrollTop;
  list.replaceChildren(
    ...found.map((app) => {
      const added = chosen.has(app.id);
      const li = row(app, added ? "Aggiunta" : "Aggiungi", `Aggiungi ${app.name}`, () =>
        save([...favorites, { id: app.id, name: app.name }]),
      );
      li.querySelector("button").disabled = added;
      return li;
    }),
  );
  list.scrollTop = scroll;
  $("none").hidden = found.length > 0;
  $("none").textContent = apps.length ? "Nessuna app corrisponde alla ricerca." : "Nessuna app trovata.";
}

$("search").addEventListener("input", () => {
  $("all").scrollTop = 0;
  renderAll();
});

async function refreshStatus() {
  const state = await invoke("get_state");
  const status = $("status");
  const code = state.code && `Codice di abbinamento: ${state.code.slice(0, 3)} ${state.code.slice(3)}`;
  const text = code || state.status;
  // Si riscrive solo se cambia, per non farlo rileggere agli screen reader.
  if (status.textContent !== text) status.textContent = text;
  status.className = code ? "code" : state.connected ? "connected" : "";
  return state;
}

async function start() {
  favorites = (await refreshStatus()).favorites;
  renderChosen();
  setInterval(() => refreshStatus().catch(showError), 1000);
  apps = await invoke("list_apps");
  renderAll();
}

start().catch(showError);
