"use strict";

const { invoke } = window.__TAURI__.core;
const { listen } = window.__TAURI__.event;

const $ = (id) => document.getElementById(id);
const BASE = navigator.userAgent.includes("Windows") ? "http://sticker.localhost/" : "sticker://localhost/";

let items = [];
let take = new Map(); // id -> "keep" | "anim" | "still" | "skip"
let loadNo = 0; // keeps the webview from showing previews of an earlier ZIP

function show(view) {
  for (const v of ["start", "loading", "review", "done"]) $(v).hidden = v !== view;
  $("bar-export").hidden = view !== "review";
}

function src(kind, id) {
  return `${BASE}${kind}/${id}?n=${loadNo}`;
}

function el(tag, props = {}, children = []) {
  const e = document.createElement(tag);
  Object.assign(e, props);
  for (const c of children) e.append(c);
  return e;
}

function img(kind, id, alt) {
  return el("img", { className: "thumb", src: src(kind, id), alt, loading: "lazy", draggable: false });
}

// --- Laden ---

$("pick").addEventListener("click", () => invoke("pick_zip"));
$("again").addEventListener("click", () => invoke("pick_zip"));
$("restart").addEventListener("click", () => show("start"));
document.addEventListener("keydown", (e) => {
  if ((e.metaKey || e.ctrlKey) && e.key.toLowerCase() === "o") {
    e.preventDefault();
    invoke("pick_zip");
  }
});

listen("loading", () => {
  $("bar").removeAttribute("value"); // indeterminate until the stickers are counted
  $("count").textContent = "ZIP-Datei wird gelesen …";
  $("start-error").hidden = true;
  show("loading");
});

listen("progress", ({ payload: p }) => {
  $("bar").max = p.total;
  $("bar").value = p.done;
  $("count").textContent = `${p.done} von ${p.total} Stickern`;
});

listen("load-error", ({ payload }) => {
  $("start-error").textContent = payload;
  $("start-error").hidden = false;
  show("start");
});

listen("loaded", ({ payload }) => {
  loadNo++;
  items = payload.items;
  take = new Map();
  for (const it of items) {
    if (it.status === "ok") take.set(it.id, "keep");
    if (it.status === "choice") take.set(it.id, it.can_animate ? "anim" : "still");
  }
  renderReview(payload.duplicates);
  show("review");
});

// Hover feedback only; the drop itself is handled natively so the page never sees file paths.
listen("tauri://drag-enter", () => ($("drop-overlay").hidden = false));
listen("tauri://drag-leave", () => ($("drop-overlay").hidden = true));
listen("tauri://drag-drop", () => ($("drop-overlay").hidden = true));

// --- Übersicht ---

const OPTIONS = [
  ["anim", "Animiert", "can_animate"],
  ["still", "Standbild", "can_still"],
  ["skip", "Weglassen", null],
];

function renderReview(duplicates) {
  const choice = items.filter((i) => i.status === "choice");
  const ready = items.filter((i) => i.status === "ok");
  const errors = items.filter((i) => i.status === "error");

  const parts = [`${items.length} Sticker`];
  if (choice.length) parts.push(`${choice.length} brauchen deine Entscheidung`);
  if (duplicates) parts.push(`${duplicates} doppelte übersprungen`);
  $("summary").textContent = parts.join(" · ");

  $("choices").hidden = choice.length === 0;
  $("choice-list").replaceChildren(...choice.map(choiceRow));
  $("ready-title").textContent = `Bereit (${ready.length})`;
  $("ready-grid").replaceChildren(...ready.map(tile));
  $("errors").hidden = errors.length === 0;
  $("error-list").replaceChildren(
    ...errors.map((e) => el("li", { textContent: `Sticker ${e.id + 1}: ${e.error}` }))
  );
  updateCount();
}

function choiceRow(it) {
  const n = it.id + 1;
  const result = img(take.get(it.id) === "still" ? "still" : "out", it.id, `Sticker ${n}, Ergebnis`);
  const info = it.can_animate
    ? `Reduziert: ${it.changes.join(", ")} · ${it.kb} KB`
    : "Auch stark reduziert zu groß. Geht nur als Standbild.";

  const seg = el("fieldset", { className: "segmented" }, [el("legend", { textContent: `Sticker ${n} übernehmen als` })]);
  for (const [value, label, flag] of OPTIONS) {
    const input = el("input", {
      type: "radio",
      name: `take-${it.id}`,
      value,
      checked: take.get(it.id) === value,
      disabled: flag ? !it[flag] : false,
    });
    input.addEventListener("change", () => setTake(it, value));
    seg.append(el("label", {}, [input, el("span", { textContent: label })]));
  }

  const li = el("li", { className: "choice" }, [
    el("div", { className: "preview" }, [img("orig", it.id, `Sticker ${n}, Original`), el("span", { textContent: "Original" })]),
    el("div", { className: "preview result" }, [result, el("span", { className: "result-label" })]),
    el("div", { className: "choice-info" }, [el("p", { className: "secondary", textContent: info }), seg]),
  ]);
  li.dataset.id = it.id;
  paintChoice(li, it);
  return li;
}

function paintChoice(li, it) {
  const t = take.get(it.id);
  li.classList.toggle("skipped", t === "skip");
  if (t !== "skip") li.querySelector(".result .thumb").src = src(t === "still" ? "still" : "out", it.id);
  li.querySelector(".result-label").textContent =
    t === "skip" ? "Wird weggelassen" : t === "still" ? "Standbild" : "Animiert";
  li.querySelectorAll("input").forEach((i) => (i.checked = i.value === t));
}

function setTake(it, value) {
  take.set(it.id, value);
  paintChoice($("choice-list").querySelector(`[data-id="${it.id}"]`), it);
  updateCount();
}

document.querySelectorAll("[data-all]").forEach((b) =>
  b.addEventListener("click", () => {
    const want = b.dataset.all;
    for (const it of items.filter((i) => i.status === "choice")) {
      // Fall back to the next possible option when this sticker cannot do the requested one.
      const ok = OPTIONS.filter(([, , f]) => !f || it[f]).map(([v]) => v);
      setTake(it, ok.includes(want) ? want : ok[0]);
    }
  })
);

function tile(it) {
  const n = it.id + 1;
  const b = el("button", { type: "button", className: "tile", title: `${it.kb} KB` }, [
    el("img", { src: src("out", it.id), alt: `Sticker ${n}`, loading: "lazy", draggable: false }),
    el("span", { className: "badge", textContent: "Weggelassen" }),
  ]);
  b.setAttribute("aria-pressed", "true");
  b.addEventListener("click", () => {
    const keep = take.get(it.id) !== "keep";
    take.set(it.id, keep ? "keep" : "skip");
    b.setAttribute("aria-pressed", String(keep));
    updateCount();
  });
  return b;
}

function chosen() {
  return items.filter((i) => take.get(i.id) && take.get(i.id) !== "skip").map((i) => ({ id: i.id, take: take.get(i.id) }));
}

function updateCount() {
  const n = chosen().length;
  const packs = Math.ceil(n / 200);
  $("export-count").textContent =
    n === 0 ? "Keine Sticker ausgewählt" : packs > 1 ? `${n} Sticker, werden auf ${packs} Packs aufgeteilt` : `${n} Sticker`;
  $("export").disabled = n === 0;
}

// --- Export ---

$("export").addEventListener("click", async () => {
  $("export").disabled = true;
  try {
    const r = await invoke("export", { name: $("pack-name").value, choices: chosen() });
    if (!r) return; // folder dialog cancelled
    $("done-title").textContent = `${r.count} Sticker gespeichert`;
    $("done-folders").textContent = r.folders.join("\n");
    show("done");
  } catch (e) {
    $("export-count").textContent = String(e);
  } finally {
    $("export").disabled = chosen().length === 0;
  }
});

$("reveal").addEventListener("click", () => invoke("reveal").catch(() => {}));
