// The time zone pickers' pure parts (settings/zoneList.ts): how a zone is named, what finds it, and each picker's list.
// This device's zone is this process's (`TZ`), and the clock is held on a winter's day and a summer's.

import { afterEach, test } from "node:test";
import assert from "node:assert/strict";
import { load } from "./ts.mjs";

const Z = await load("settings/zoneList");
const { optionsFound } = await load("settings/find");

const realTz = process.env.TZ;
const realNow = Date.now;
const on = (tz) => (process.env.TZ = tz);
const at = (iso) => (Date.now = () => Date.parse(iso));
const WINTER = "2026-12-25T12:00:00Z";
/** An option as its row draws it: name, chip, second line, end. */
const parts = (o) => [o.value, o.name, o.tag, o.hint, o.end];
afterEach(() => {
  Date.now = realNow;
  if (realTz === undefined) delete process.env.TZ;
  else process.env.TZ = realTz;
});

test("a zone is named by its city and its offset now", () => {
  at(WINTER);
  for (const [zone, said] of [
    ["Asia/Dubai", "Dubai (GMT+4)"],
    ["America/New_York", "New York (GMT-5)"],
    ["Europe/London", "London (GMT+0)"],
    ["Asia/Tokyo", "Tokyo (GMT+9)"],
    ["Asia/Kolkata", "Kolkata (GMT+5:30)"],
    ["America/St_Johns", "St. John's (GMT-3:30)"],
    ["America/Argentina/Buenos_Aires", "Buenos Aires (GMT-3)"],
    ["America/Indiana/Knox", "Knox, Indiana (GMT-6)"],
    ["America/North_Dakota/Center", "Center, North Dakota (GMT-6)"],
    ["America/Port-au-Prince", "Port-au-Prince (GMT-5)"],
    ["America/St_Lucia", "St. Lucia (GMT-4)"],
    // Its own offset, said once.
    ["UTC", "UTC"],
    ["Etc/UTC", "UTC"],
    ["GMT", "UTC"],
    // Names a browser still lists under the old one.
    ["Asia/Calcutta", "Kolkata (GMT+5:30)"],
    ["Asia/Saigon", "Ho Chi Minh (GMT+7)"],
    ["Europe/Kiev", "Kyiv (GMT+2)"],
    // An offset's own id counts the other way round.
    ["Etc/GMT-4", "GMT+4"],
    ["Etc/GMT+5", "GMT-5"],
    // Not one the browser knows: said as it is, never thrown.
    ["Mars/Olympus", "Mars/Olympus"],
    ["Not_A Zone", "Not A Zone"],
    ["", ""],
  ])
    assert.equal(Z.formatZone(zone), said, zone);
  // In a picker each part has a place of its own, and an offset that is the name is not said again.
  for (const [zone, ...parts] of [
    ["Asia/Dubai", "Dubai", "United Arab Emirates", "GMT+4"],
    ["UTC", "UTC", undefined, undefined],
    ["Etc/GMT-4", "GMT+4", undefined, undefined],
    ["Mars/Olympus", "Mars/Olympus", undefined, undefined],
  ]) {
    const o = Z.zoneEntry(zone);
    assert.deepEqual([o.name, o.hint, o.end], parts, zone);
  }
  at("2026-07-15T12:00:00Z");
  assert.equal(Z.formatZone("America/New_York"), "New York (GMT-4)", "its clocks moved");
  assert.equal(Z.formatZone("Europe/London"), "London (GMT+1)");
});

test("the workspace's list: this device's zone, Auto-detect, the saved one, then every other once, by city", () => {
  at(WINTER);
  on("Asia/Dubai");
  const list = Z.workspaceZoneOptions("Europe/London", "America/New_York");
  assert.deepEqual(list.slice(0, 3).map(parts), [
    ["Asia/Dubai", "Dubai", "This device", "United Arab Emirates", "GMT+4"],
    ["auto", "Auto-detect (System)", undefined, "Follows this hub", "GMT-5"],
    ["Europe/London", "London", undefined, "United Kingdom", "GMT+0"],
  ], "the saved one in sight as it opens");
  // One of the first two is the saved one: the rest follow at once.
  for (const saved of ["auto", "Asia/Dubai"]) assert.equal(Z.workspaceZoneOptions(saved)[2].value, "Africa/Abidjan", saved);
  assert.deepEqual(parts(Z.workspaceZoneOptions("auto")[1]), ["auto", "Auto-detect (System)", undefined, "Follows this hub", undefined], "until the hub has said which");
  assert.equal(Z.workspaceZoneOptions("auto", "UTC")[1].end, "UTC");
  for (const saved of ["auto", "UTC", "Asia/Dubai", "Asia/Kolkata", "Asia/Calcutta", "Etc/UTC", "Mars/Olympus"]) {
    const all = Z.workspaceZoneOptions(saved);
    assert.equal(new Set(all.map((o) => o.value)).size, all.length, `${saved}: a value twice`);
    assert.equal(new Set(all.map((o) => `${o.name}|${o.hint}`)).size, all.length, `${saved}: two rows that read the same`);
    assert.equal(all.filter((o) => o.value === saved).length, 1, `${saved} is offered, as it is saved`);
    assert.equal(all.filter((o) => o.name === "UTC").length, 1);
  }
  const cities = list.slice(3).map((o) => o.name);
  assert.deepEqual(cities, [...cities].sort(new Intl.Collator("en").compare));
  assert.ok(list.length >= Z.ZONES.length, "none left out");
  // This device on the saved zone under its other name: one row, the saved one.
  on("Asia/Calcutta");
  assert.equal(Z.workspaceZoneOptions("Asia/Kolkata")[0].value, "Asia/Kolkata");
});

test("Usage's list: this device's zone, Auto-detect that follows it, the hub's, the saved one; a native select groups it", () => {
  at(WINTER);
  on("America/New_York");
  const list = Z.zoneOptions("Europe/Paris", "Asia/Dubai");
  assert.deepEqual(list.slice(0, 5).map(parts), [
    ["America/New_York", "New York", "This device", "United States", "GMT-5"],
    ["auto", "Auto-detect (System)", undefined, "Follows this device", "GMT-5"],
    ["", "This hub", undefined, "Dubai", "GMT+4"],
    ["Europe/Paris", "Paris", undefined, "France", "GMT+1"],
    ["Africa/Abidjan", "Abidjan", undefined, "Côte d’Ivoire", "GMT+0"],
  ]);
  // On UTC the hub's place is its offset, said once; until it has said which, it is offered by name alone.
  assert.deepEqual(parts(Z.zoneOptions("", "UTC")[2]), ["", "This hub", undefined, undefined, "UTC"]);
  assert.deepEqual(parts(Z.zoneOptions("", "")[2]), ["", "This hub", undefined, undefined, undefined]);
  assert.deepEqual(["Asia/Dubai", "UTC", undefined].map(Z.hubZoneName), ["This hub (Dubai)", "This hub (UTC)", "This hub"]);
  assert.equal(new Set(list.map((o) => o.value)).size, list.length);
  const [mine, rest] = Z.zoneGroups("Mars/Olympus");
  assert.deepEqual([mine.label, mine.options], ["This device", [{ value: "America/New_York", name: "New York (GMT-5)" }]]);
  assert.ok(rest.options.some((o) => o.value === "Mars/Olympus") && rest.options.some((o) => o.value === "UTC"));
  assert.ok(!rest.options.some((o) => o.value === "America/New_York" || o.value === "auto"));
});

test("a zone is found by its city, country, abbreviation, offset or id, all year round", () => {
  at(WINTER);
  on("Asia/Dubai");
  const list = Z.workspaceZoneOptions("auto");
  const finds = (typed) => optionsFound(list, typed).map((o) => o.name);
  for (const [typed, city] of [
    ["dubai", "Dubai"], ["UAE", "Dubai"], ["United Arab Emirates", "Dubai"], ["GST", "Dubai"], ["GMT+4", "Dubai"], ["UTC+4", "Dubai"], ["+4", "Dubai"], ["Asia/Dubai", "Dubai"], ["abu dhabi", "Dubai"],
    ["new york", "New York"], ["America/New_York", "New York"], ["USA", "New York"], ["EST", "New York"], ["EDT", "New York"], ["ET", "New York"], ["-5", "New York"],
    ["PST", "Los Angeles"], ["PDT", "Los Angeles"], ["san francisco", "Los Angeles"],
    ["UK", "London"], ["BST", "London"], ["GMT", "London"],
    ["CET", "Berlin"], ["CEST", "Berlin"], ["Germany", "Berlin"], ["France", "Paris"], ["Estonia", "Tallinn"], ["EET", "Tallinn"],
    ["IST", "Kolkata"], ["India", "Kolkata"], ["mumbai", "Kolkata"], ["calcutta", "Kolkata"], ["Asia/Kolkata", "Kolkata"], ["5:30", "Kolkata"], ["+05:30", "Kolkata"], ["GMT+05:30", "Kolkata"],
    ["+04:00", "Dubai"], ["GMT+04:00", "Dubai"], ["UTC+04:00", "Dubai"], ["-05:00", "New York"], ["GMT-05:00", "New York"], ["+00:00", "London"],
    ["HST", "Honolulu"], ["HST", "Adak"], ["HDT", "Adak"], ["AKST", "Anchorage"], ["AKDT", "Anchorage"],
    ["Japan", "Tokyo"], ["JST", "Tokyo"], ["Australia", "Sydney"], ["AEST", "Sydney"], ["Singapore", "Singapore"], ["Saudi", "Riyadh"], ["Turkey", "Istanbul"], ["sao paulo", "São Paulo"], ["UTC", "UTC"],
  ])
    assert.ok(finds(typed).includes(city), `${typed}: ${finds(typed).slice(0, 8).join(", ")}`);
  assert.deepEqual(finds("UAE"), ["Dubai"]);
  assert.deepEqual(finds("Estonia"), ["Tallinn"]);
  assert.deepEqual(finds("zzz"), []);
  assert.ok(!finds("+04:00").includes("New York") && !finds("AKST").includes("New York"));
  // One the browser does not know is found by its name alone, never as UTC or by an offset it has not.
  const mars = Z.zoneEntry("Mars/Olympus");
  for (const typed of ["mars", "olympus", "Mars/Olympus"]) assert.equal(optionsFound([mars], typed).length, 1, typed);
  for (const typed of ["UTC", "GMT", "+0", "undefined"]) assert.equal(optionsFound([mars], typed).length, 0, typed);
});

test("a search puts the zones named so first", () => {
  at(WINTER);
  on("America/New_York");
  const list = Z.workspaceZoneOptions("Asia/Tokyo", "Europe/London");
  const found = (typed) => optionsFound(list, typed).map((o) => o.value);
  assert.deepEqual(found("london"), ["Europe/London"]);
  assert.deepEqual(found("this device"), ["America/New_York"], "by its chip");
  assert.equal(found("UAE")[0], "Asia/Dubai");
  assert.equal(found("GMT+4")[0], "Europe/Astrakhan");
  assert.equal(found("auto")[0], "auto");
  assert.equal(found("utc")[0], "UTC");
  // Within each, the list's own order; and nothing typed finds the list as it is.
  const places = found("utc").map((v) => list.findIndex((o) => o.value === v));
  assert.deepEqual(places.slice(1), places.slice(1).sort((a, b) => a - b));
  assert.equal(optionsFound(list, "  "), list);
});

test("the hub's machine's zone, from settings.defaults: its own, else the one in use only while on auto", () => {
  assert.equal(Z.hubZoneOf({ is_auto: true, system: "Asia/Dubai", in_use: "Asia/Dubai" }), "Asia/Dubai");
  assert.equal(Z.hubZoneOf({ is_auto: false, system: "Asia/Dubai", in_use: "Europe/London" }), "Asia/Dubai");
  assert.equal(Z.hubZoneOf({ is_auto: true, system: null, in_use: "UTC" }), "UTC", "a machine that says none is on UTC");
  assert.equal(Z.hubZoneOf({ is_auto: false, system: null, in_use: "Europe/London" }), "", "the workspace's zone is not the hub's");
  assert.equal(Z.hubZoneOf(undefined), "");
});

test("every zone the browser lists has its country, and none is named by a raw id", () => {
  at(WINTER);
  const bare = Z.ZONES.filter((z) => z.includes("/") && !z.startsWith("Etc/") && !Z.zoneEntry(z).hint);
  assert.deepEqual(bare, [], "a zone with no country (tzdata's zone.tab has it)");
  for (const z of Z.ZONES) {
    const { name, end } = Z.zoneEntry(z);
    assert.match(name, /^[^_/·]+$/, z);
    if (name !== "UTC") assert.match(end, /^GMT[+-]\d{1,2}(:\d\d)?$/, z);
  }
});

test("a list costs no formatter until it is drawn", () => {
  at("2031-01-01T00:00:00Z");
  const real = Intl.DateTimeFormat;
  let made = 0;
  Intl.DateTimeFormat = function (...a) {
    made++;
    return new real(...a);
  };
  try {
    const list = Z.workspaceZoneOptions("Europe/London");
    assert.ok(made <= 3, `${made} formatters to build the list`);
    made = 0;
    list.find((o) => o.value === "Europe/London").name;
    assert.equal(made, 1, "one for the row's own");
    for (const o of list) o.name;
    const drawn = made;
    for (const o of Z.workspaceZoneOptions("Asia/Tokyo")) o.name;
    assert.ok(made <= drawn + 3, "each once an hour");
  } finally {
    Intl.DateTimeFormat = real;
  }
});
