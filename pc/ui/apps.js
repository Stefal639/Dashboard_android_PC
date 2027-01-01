"use strict";

let favorites = [];
let apps = null;
const appIcons = new Map();

/** L'icona si chiede solo quando la riga diventa visibile. */
const visible = new IntersectionObserver((entries) => {
  for (const { isIntersecting, target } of entries) {
    if (!isIntersecting) continue;
    visible.unobserve(target);
    const id = target.dataset.id;
    if (!appIcons.has(id)) appIcons.set(id, invoke("app_icon", { id }).catch(() => null));
    appIcons.get(id).then((png) => {
      if (!png) return;
      const img = element("img");
      img.src = `data:image/png;base64,${png}`;
      img.alt = "";
      img.draggable = false;
      target.querySelector(".noicon")?.replaceWith(img);
    });
  }
});

function appRow(app, action) {
  const li = element("li");
  li.dataset.id = app.id;
  const name = element("span", "name", app.name);
  name.title = app.name;
  li.append(element("span", "noicon"), name, action);
  visible.observe(li);
  return li;
}

async function saveFavorites(next) {
  const previous = favorites;
  favorites = next;
  renderApps();
  try {
    await invoke("set_favorites", { favorites });
    showError(null);
  } catch (error) {
    favorites = previous;
    renderApps();
    showError(error);
  }
}

function renderApps() {
  fill($("chosen"), favorites.map((app) => {
    const remove = button("Togli", `Togli ${app.name}`, () =>
      saveFavorites(favorites.filter((f) => f.id !== app.id)));
    const li = appRow(app, remove);
    li.tabIndex = 0;
    li.draggable = true;
    return li;
  }));
  $("empty").hidden = favorites.length > 0;

  if (!apps) return;
  const chosen = new Set(favorites.map((f) => f.id));
  const found = apps.filter((app) => matches($("search").value, app.name));
  fill($("all"), found.map((app) => {
    const added = chosen.has(app.id);
    const add = button(added ? "Aggiunta" : "Aggiungi", `Aggiungi ${app.name}`, () =>
      saveFavorites([...favorites, { id: app.id, name: app.name }]));
    add.disabled = added;
    return appRow(app, add);
  }));
  $("none").hidden = found.length > 0;
  $("none").textContent = apps.length ? "Nessuna app corrisponde alla ricerca." : "Nessuna app trovata.";
}

makeSortable($("chosen"), (order) => saveFavorites(order.map((i) => favorites[i])));
$("search").addEventListener("input", () => {
  $("all").scrollTop = 0;
  renderApps();
});

async function startApps(saved) {
  favorites = saved;
  renderApps();
  apps = await invoke("list_apps");
  renderApps();
}
