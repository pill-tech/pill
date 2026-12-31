/*parts:begin*/
/* ---- the retrofit's shared parts, the same in every stock View ---- */
var skEl = function (tag, cls, text) { var e = document.createElement(tag); if (cls) e.className = cls; if (text !== undefined && text !== null) e.textContent = text; return e; };
var skIcon = function (name, tone, label, size) {
  var i = skEl("pill-icon"); i.setAttribute("name", name);
  if (tone) i.setAttribute("data-tone", tone);
  if (label) i.setAttribute("label", label);
  if (size) i.setAttribute("size", String(size));
  return i;
};
/* A menu under the button that was pressed. Gives the id chosen, or null. */
var skMenu = function (button, items) {
  button.setAttribute("aria-expanded", "true");
  return Promise.resolve().then(function () { return pill.menu({ items: items, anchor: button }); }).catch(function () { return null; }).then(function (id) {
    button.removeAttribute("aria-expanded");
    if (document.activeElement === document.body) button.focus();
    return typeof id === "string" ? id : null;
  });
};
/* An action. `menu`: it opens one, and says so with a chevron. */
var skButton = function (text, kind, press, o) {
  var b = skEl("button", "u-btn" + (kind ? " " + kind : "")); b.type = "button";
  if (o && o.icon) b.append(skIcon(o.icon));
  b.append(skEl("span", null, text));
  if (o && o.menu) { b.setAttribute("aria-haspopup", "menu"); b.append(skIcon("chevron-down", null, null, 14)); }
  if (press) b.addEventListener("click", function () { press(b); });
  return b;
};
/* The bar's search: it opens in the tabs' place, by its button or, where the list shows, by `/`. Escape closes it and lets the words go. */
var skSearch = function (o) {
  var set = function (on) {
    o.field.hidden = !on; o.tabs.hidden = on;
    o.button.setAttribute("aria-expanded", String(on));
    o.button.setAttribute("aria-label", on ? "Close search" : "Search");
    o.button.replaceChildren(skIcon(on ? "x" : "search"));
    if (on) return o.input.focus();
    if (o.input.value) { o.input.value = ""; o.onInput(""); }
    o.button.focus();
  };
  o.button.addEventListener("click", function () { set(o.field.hidden); });
  o.input.addEventListener("input", function () { o.onInput(o.input.value); });
  o.input.addEventListener("keydown", function (e) { if (e.key === "Escape") { e.preventDefault(); set(false); } });
  document.addEventListener("keydown", function (e) {
    var t = e.target;
    if (e.key !== "/" || e.metaKey || e.ctrlKey || e.altKey || (t && t.closest && t.closest("input, textarea, select"))) return;
    if (o.button.closest('[data-stack][data-show="detail"]')) return;
    e.preventDefault(); set(true);
  });
  return { open: function (on) { if (on === o.field.hidden) set(on); } };
};
/* Facts on a line, a mid-dot between: a string with them in it, or a list of strings and nodes. */
var skDots = function (into, words) {
  (Array.isArray(words) ? words : String(words).split(" \u00b7 ")).forEach(function (w, i) { var f = skEl("span", "sk-f"); if (i) f.append(skEl("span", "sk-dot", " \u00b7 ")); f.append(w); into.append(f); });
  return into;
};
/* A section of the detail: a quiet heading that folds, what it comes to at the line's end, then its parts. */
var skSec = function (into, title, tally) {
  var s = skEl("section", "u-isec"), h = skEl("div", "u-isec-h"), t = skEl("button", "u-isec-t"), b = skEl("div");
  s.setAttribute("aria-label", title); t.type = "button"; t.setAttribute("aria-expanded", "true");
  t.append(skEl("span", null, title), skIcon("chevron-down", null, null, 14)); h.append(t);
  if (tally) { var n = skEl("span", "u-tally"); n.append(skDots(skEl("span"), tally)); h.append(n); }
  t.addEventListener("click", function () { b.hidden = !b.hidden; t.setAttribute("aria-expanded", String(!b.hidden)); });
  s.append(h, b); into.append(s); return b;
};
/* What waits on a decision, first in the detail: one panel, its icon in its tone. */
var skCall = function (into, tone, icon, title, note) {
  var c = skEl("section", "u-panel sk-call"), h = skEl("div", "sk-call-h");
  c.setAttribute("aria-label", title); h.append(skIcon(icon, tone), skEl("span", null, title));
  if (note) h.append(skEl("small", null, note));
  c.append(h); into.append(c); return c;
};
/* The one thing that needs a look, over the list: a press opens it; Discuss stands beside it. */
var skAttn = function (into, o) {
  into.textContent = ""; into.hidden = !o; if (!o) return;
  var g = skEl("button", "sk-attn-go"), w = skEl("span", "u-clip"), m = skEl("span", "sk-m"); g.type = "button";
  g.setAttribute("aria-label", o.verb + ": " + o.title);
  m.append(skDots(skEl("span"), o.note)); w.append(skEl("span", "sk-t", o.title), m);
  g.append(skIcon(o.icon, o.tone), w, skIcon("chevron-right", null, null, 14)); g.addEventListener("click", o.open); into.append(g);
  if (o.discuss) { var d = skEl("button", "u-ib"); d.type = "button"; d.setAttribute("aria-label", "Discuss: " + o.title); d.append(skIcon("message")); d.addEventListener("click", o.discuss); into.append(d); }
};
/* The View's settings (`pill-customize`): what the member chose, else each one's default. `follow` hears a change. */
var skPrefs = (function () {
  var el = document.getElementById("pill-customize"), heard = [];
  var read = function () {
    var out = {};
    try {
      var c = JSON.parse(el.textContent), v = c.values || {};
      c.controls.forEach(function (k) { out[k.id] = k.id in v ? v[k.id] : k["default"]; });
    } catch (e) { /* no block: the View's own defaults */ }
    return out;
  };
  var p = { now: read(), follow: function (fn) { heard.push(fn); } };
  document.addEventListener("pill:customize", function () { p.now = read(); heard.forEach(function (fn) { fn(p.now); }); });
  return p;
})();
/*parts:end*/