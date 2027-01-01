"use strict";

const { invoke } = window.__TAURI__.core;
const $ = (id) => document.getElementById(id);

function showError(error) {
  $("error").textContent = error ? `Operazione non riuscita: ${error}` : "";
  $("error").hidden = !error;
}

function element(tag, className, text) {
  const node = document.createElement(tag);
  if (className) node.className = className;
  if (text !== undefined) node.textContent = text;
  return node;
}

function button(text, description, onClick) {
  const node = element("button", "", text);
  node.type = "button";
  node.setAttribute("aria-label", description);
  if (onClick) node.addEventListener("click", onClick);
  return node;
}

/** Vero se il testo contiene tutte le parole cercate. */
function matches(search, ...texts) {
  const text = texts.join(" ").toLowerCase();
  return search.toLowerCase().split(/\s+/).every((word) => text.includes(word));
}

/** Sostituisce le righe di un elenco senza perdere la posizione. */
function fill(list, rows) {
  const scroll = list.scrollTop;
  list.replaceChildren(...rows);
  list.scrollTop = scroll;
}

/**
 * Rende riordinabili le righe di un elenco, con il mouse o con Alt + frecce.
 * `onMove` riceve il nuovo ordine come elenco degli indici precedenti.
 */
function makeSortable(list, onMove) {
  const rows = () => [...list.children];
  let dragged = null;
  let before = [];

  list.addEventListener("dragstart", (e) => {
    dragged = e.target.closest("li");
    before = rows();
    e.dataTransfer.effectAllowed = "move";
    e.dataTransfer.setData("text/plain", "");
    dragged.classList.add("dragging");
  });
  list.addEventListener("dragover", (e) => {
    if (!dragged) return;
    e.preventDefault();
    const next = rows().find((li) => {
      const box = li.getBoundingClientRect();
      return li !== dragged && e.clientY < box.top + box.height / 2;
    });
    if ((next ?? null) !== dragged.nextElementSibling) list.insertBefore(dragged, next ?? null);
  });
  list.addEventListener("drop", (e) => e.preventDefault());
  list.addEventListener("dragend", () => {
    dragged.classList.remove("dragging");
    dragged = null;
    const order = rows().map((li) => before.indexOf(li));
    if (order.some((from, to) => from !== to)) onMove(order);
  });
  list.addEventListener("keydown", (e) => {
    const from = rows().indexOf(e.target);
    const to = from + { ArrowUp: -1, ArrowDown: 1 }[e.key];
    if (from < 0 || !e.altKey || !(to >= 0 && to < list.children.length)) return;
    e.preventDefault();
    const order = rows().map((_, i) => i);
    order.splice(to, 0, ...order.splice(from, 1));
    onMove(order);
    list.children[to].focus();
  });
}
