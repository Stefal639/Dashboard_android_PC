"use strict";

let shownCalendars = null;

function describeCalendar({ events, error }) {
  if (error) return error;
  if (events === null) return "Lettura in corso…";
  if (events === 0) return "Nessun impegno nei prossimi 7 giorni";
  return events === 1 ? "1 impegno nei prossimi 7 giorni" : `${events} impegni nei prossimi 7 giorni`;
}

async function refreshCalendars() {
  const calendars = await invoke("get_calendars");
  // Si ridisegna solo se cambia, per non annullare una conferma in corso.
  const text = JSON.stringify(calendars);
  if (text === shownCalendars) return;
  shownCalendars = text;
  $("no-calendars").hidden = calendars.length > 0;
  fill($("calendars"), calendars.map((calendar, index) => {
    const row = element("li");
    const name = element("span", "name", calendar.name);
    name.append(element("small", calendar.error ? "problem" : "", describeCalendar(calendar)));
    const remove = button("Togli", `Togli ${calendar.name}`);
    confirmTwice(remove, "Conferma", async () => {
      await invoke("remove_calendar", { index }).then(() => showError(null), showError);
      await refreshCalendars();
    });
    row.append(name, remove);
    return row;
  }));
}

$("calendar-form").addEventListener("submit", async (e) => {
  e.preventDefault();
  const submit = e.submitter ?? e.target.querySelector("button");
  submit.disabled = true;
  submit.textContent = "Lettura…";
  try {
    await invoke("add_calendar", { address: $("calendar-address").value });
    $("calendar-address").value = "";
    showError(null);
  } catch (error) {
    showError(error);
  }
  submit.disabled = false;
  submit.textContent = "Aggiungi calendario";
  refreshCalendars().catch(showError);
});
