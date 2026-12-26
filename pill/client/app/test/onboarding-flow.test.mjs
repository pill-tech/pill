// The rebuilt setup guide's take (src/onboarding/flow/take.ts), stepped with no page: at every shape of screen no
// capsule goes through another on its way in or out of the first screen, what is there at the end is what the scene
// says, and what setup has come to is what the capsule shows.

import { test } from "node:test";
import assert from "node:assert/strict";
import { load } from "./ts.mjs";

const { Take, LONG, LANDS } = await load("onboarding/flow/take");
const FLOORS = {
  desktop: { w: 1440, h: 900, room: { x: 659, y: 0, w: 781, h: 900 }, wide: true },
  desk: { w: 1920, h: 1080, room: { x: 920, y: 0, w: 1000, h: 1080 }, wide: true },
  laptop: { w: 1280, h: 720, room: { x: 590, y: 0, w: 690, h: 720 }, wide: true },
  tablet: { w: 834, h: 1194, room: { x: 0, y: 0, w: 834, h: 800 }, wide: false },
  phone: { w: 390, h: 844, room: { x: 0, y: 0, w: 390, h: 462 }, wide: false },
  small: { w: 360, h: 640, room: { x: 0, y: 0, w: 360, h: 300 }, wide: false },
};
const FACTS = { name: "Pill-E", ready: false, paired: false, inviting: false, agent: 0, allowed: -1, link: "off", device: "Studio Mac" };
const take = (floor, act = "meet", facts = FACTS) => {
  const t = new Take();
  t.act = act;
  t.know(facts);
  t.lay(floor);
  return t;
};
/** On by `secs`, each step looked at. */
const run = (t, secs, each = () => {}) => {
  for (let i = 0; i < secs * 60; i++) (t.play(1 / 60), each(i / 60));
};
/** How far apart two lie, side to side; under 0, one is in the other. */
const between = (a, b) => {
  const ends = (c) => {
    const r = c.len.x / LONG / 2;
    const [x, y] = [Math.cos(c.tilt.x) * (c.len.x / 2 - r), -Math.sin(c.tilt.x) * (c.len.x / 2 - r)];
    return { r, p: Array.from({ length: 25 }, (_, i) => [c.x.x + x * (i / 12 - 1), c.y.x + y * (i / 12 - 1)]) };
  };
  const [A, B] = [ends(a), ends(b)];
  let d = Infinity;
  for (const p of A.p) for (const q of B.p) d = Math.min(d, Math.hypot(p[0] - q[0], p[1] - q[1]));
  return d - A.r - B.r;
};
const seen = (c, f) => c.fade.x > 0.01 && Math.abs(c.x.x - f.w / 2) < f.w / 2 + c.len.x / 2 && Math.abs(c.y.x - f.h / 2) < f.h / 2 + c.len.x / 2;

test("the way in: no capsule goes through another, on any screen", () => {
  for (const [name, floor] of Object.entries(FLOORS)) {
    const t = take(floor);
    run(t, 4, (at) => {
      const all = [t.pill, ...t.others].filter((c) => seen(c, floor));
      for (let i = 0; i < all.length; i++) for (let j = 0; j < i; j++) assert.ok(between(all[i], all[j]) > -1, `${name}, ${at.toFixed(2)}s: ${all[i].finish.id} in ${all[j].finish.id} by ${(-between(all[i], all[j])).toFixed(0)}px`);
    });
    assert.ok(t.others.filter((c) => seen(c, floor)).length >= 5, `${name}: there are several`);
  }
});

test("the way in while the name comes, the room settles and a device is found: none goes through another, and each ends where the last room has it", () => {
  for (const [name, floor] of Object.entries(FLOORS)) for (const when of [1, 4, 8, 14, 22]) {
    const t = take(floor);
    const later = { ...floor, room: { ...floor.room, h: floor.room.h - 12 } };
    let n = 0;
    run(t, 4, (at) => {
      if (++n === when) (t.know({ ...FACTS, name: "Otto" }), t.lay(later), t.know({ ...FACTS, name: "Otto", inviting: true }));
      const all = [t.pill, ...t.others].filter((c) => seen(c, floor));
      for (let i = 0; i < all.length; i++) for (let j = 0; j < i; j++) assert.ok(between(all[i], all[j]) > -1, `${name}, learned at frame ${when}, ${at.toFixed(2)}s: ${all[i].finish.id} in ${all[j].finish.id} by ${(-between(all[i], all[j])).toFixed(0)}px`);
    });
    const rest = take(later);
    run(rest, 4);
    [t.pill, ...t.others].forEach((c, i) => assert.ok(Math.hypot(c.x.x - [rest.pill, ...rest.others][i].x.x, c.y.x - [rest.pill, ...rest.others][i].y.x) < 1, `${name}, learned at frame ${when}: ${c.finish.id}`));
  }
});

test("told: every one of them has it, the nearest first", () => {
  const t = take(FLOORS.desktop);
  run(t, 4);
  t.tell("Prices include tax");
  assert.equal(t.pill.words, "Prices include tax", "the one told has it at once");
  const when = new Map();
  run(t, 4, (at) => {
    for (const c of t.others) if (c.words === "Prices include tax" && !when.has(c)) when.set(c, at);
  });
  assert.equal(when.size, t.others.length);
  const far = (c) => Math.hypot(c.x.x - t.pill.x.x, c.y.x - t.pill.y.x);
  const [first, last] = [[...t.others].sort((a, b) => far(a) - far(b))[0], [...t.others].sort((a, b) => far(b) - far(a))[0]];
  assert.ok(when.get(first) < when.get(last));
});

test("on from the first screen: the others are off the page, and come back to where they were", () => {
  for (const [name, floor] of Object.entries(FLOORS)) {
    const t = take(floor);
    run(t, 4);
    const were = t.others.map((c) => [c.x.x, c.y.x]);
    t.go("name");
    run(t, 4);
    for (const c of t.others) assert.ok(!seen(c, floor), `${name}: ${c.finish.id} is still there`);
    assert.equal(t.pill.words, "Pill-E");
    t.go("meet");
    run(t, 4);
    t.others.forEach((c, i) => assert.ok(Math.hypot(c.x.x - were[i][0], c.y.x - were[i][1]) < 1, `${name}: ${c.finish.id}`));
  }
});

test("the cap is off until something can run, and is heard to go on once", () => {
  const t = take(FLOORS.desktop, "power");
  run(t, 3);
  assert.ok(t.pill.gap.x > 0.3, "off");
  let shut = 0;
  t.pill.onShut = () => shut++;
  t.know({ ...FACTS, ready: true });
  run(t, 3);
  assert.equal(t.pill.gap.x, 0);
  assert.equal(shut, 1);
});

test("a place is made for the second one while a device can come in; it lands there, on the page and clear of the first", () => {
  for (const [name, floor] of Object.entries(FLOORS)) {
    const t = take(floor, "phone", { ...FACTS, ready: true });
    assert.equal(t.vacant, false, "none yet");
    t.know({ ...FACTS, ready: true, inviting: true });
    run(t, 3);
    assert.equal(t.vacant, true);
    const seat = t.seat();
    t.know({ ...FACTS, ready: true, inviting: true, paired: true });
    run(t, 4);
    assert.equal(t.vacant, false);
    assert.ok(Math.hypot(t.twin.x.x - seat.x, t.twin.y.x - seat.y) < 1, `${name}: where its place was`);
    assert.ok(t.twin.fade.x > 0.99);
    assert.equal(t.twin.words, "Pill-E");
    assert.ok(between(t.pill, t.twin) > 0, `${name}: clear of the first`);
    assert.ok(t.twin.x.x + t.twin.len.x / 2 < floor.w, `${name}: whole`);
  }
});

test("at rest nothing asks to be drawn", () => {
  for (const act of ["meet", "name", "power", "mac", "phone", "agent", "ready"]) {
    const t = take(FLOORS.phone, act);
    run(t, 8);
    assert.equal(t.play(1 / 60).moving, false, act);
  }
});

test("news that changes nothing of it asks for nothing to be drawn; news that does, does", () => {
  const t = take(FLOORS.desktop, "power");
  run(t, 3);
  let woke = 0;
  t.onWake = () => woke++;
  t.know({ ...FACTS });
  assert.equal(woke, 0, "the same, said again");
  t.know({ ...FACTS, ready: true });
  assert.ok(woke > 0);
});

test("drawn after the flat ones have stood in: each is where its flat one stood, its words on it, and none flies in again", () => {
  for (const [name, floor] of Object.entries(FLOORS)) {
    const t = take(floor);
    // the drawing is late: nothing has stepped it, and the flat ones are put where each comes to rest
    t.still();
    t.tell("Prices include tax");
    const stood = [t.pill, ...t.others].map((c) => [c.x.to, c.y.to]);
    t.drawn();
    [t.pill, ...t.others].forEach((c, i) => {
      assert.deepEqual([c.x.x, c.y.x], stood[i], `${name}: ${c.finish.id}`);
      assert.deepEqual([c.words, c.inked.x], ["Prices include tax", 1], `${name}: ${c.finish.id}`);
    });
    // and what comes next is stepped again, each at its own time
    t.go("name");
    t.play(1 / 60);
    assert.ok(t.others.some((c, i) => c.x.to === stood[i + 1][0]), `${name}: not all of them sent on at once`);
    run(t, 4);
    for (const c of t.others) assert.ok(!seen(c, floor), `${name}: ${c.finish.id} is still there`);
  }
});

test("a window made another size: everything is where it is to be at once", () => {
  const t = take(FLOORS.desktop, "name");
  run(t, 3);
  t.lay(FLOORS.phone);
  t.play(0);
  const fresh = take(FLOORS.phone, "name");
  assert.ok(Math.abs(t.pill.x.x - fresh.pill.x.x) < 1 && Math.abs(t.pill.len.x - fresh.pill.len.x) < 1);
});

/** The room each screen's words leave on a narrow window, as flow.css gives it: a move is into another one. */
const ROOMS = { tablet: { meet: 800, power: 382, mac: 382, phone: 382, join: 382, name: 700 }, phone: { meet: 462, power: 169, mac: 169, phone: 169, join: 169, name: 420 }, small: { meet: 300, power: 128, mac: 128, phone: 128, join: 128, name: 240 } };
const roomed = (name, act) => ({ ...FLOORS[name], room: { ...FLOORS[name].room, y: act === "meet" || !ROOMS[name] ? FLOORS[name].room.y : 60, h: ROOMS[name]?.[act] ?? FLOORS[name].room.h } });
/** From one screen to another, the page laid out again a frame after, as the browser says it: the least gap there was. */
const least = (name, from, to, facts = FACTS) => {
  const t = take(roomed(name, "meet"));
  run(t, 4);
  if (from !== "meet") (t.go(from), t.play(1 / 60), t.lay(roomed(name, from)), t.know(facts), run(t, 4));
  let gap = Infinity;
  t.go(to);
  t.play(1 / 60);
  t.lay(roomed(name, to));
  run(t, 4, () => {
    // (the second one comes out from behind the first, and goes back behind it: never apart)
    const all = [t.pill, ...t.others].filter((c) => seen(c, FLOORS[name]));
    for (let i = 0; i < all.length; i++) for (let j = 0; j < i; j++) gap = Math.min(gap, between(all[i], all[j]));
  });
  return { gap, t };
};

test("back to the first screen, and on to this Mac's: no capsule goes through another, with the room made another size", () => {
  for (const name of Object.keys(FLOORS)) {
    for (const from of ["power", "mac", "phone", "name"]) {
      const { gap, t } = least(name, from, "meet");
      assert.ok(gap > -1, `${name}, ${from} back to the first: ${gap.toFixed(1)}px`);
      const rest = take(roomed(name, "meet"));
      run(rest, 4);
      t.others.forEach((c, i) => assert.ok(Math.hypot(c.x.x - rest.others[i].x.x, c.y.x - rest.others[i].y.x) < 1, `${name}, from ${from}: ${c.finish.id} is where it was`));
    }
    for (const [from, to] of [["power", "mac"], ["mac", "phone"], ["phone", "mac"], ["mac", "power"]]) assert.ok(least(name, from, to).gap > -1, `${name}, ${from} to ${to}`);
    // Straight in from the first screen is a typed address alone: held to Connect's own way in, not to none.
    assert.ok(least(name, "meet", "mac").gap >= Math.min(-1, least(name, "meet", "power").gap) - 0.5, `${name}: ${least(name, "meet", "mac").gap.toFixed(1)} against ${least(name, "meet", "power").gap.toFixed(1)}`);
  }
});

test("on this Mac's screen it is whole whatever was skipped, a little from where the last screen had it", () => {
  for (const name of Object.keys(FLOORS)) {
    const [power, mac, phone] = ["power", "mac", "phone"].map((act) => {
      const t = take(roomed(name, act), act);
      run(t, 4);
      return t.pill;
    });
    assert.equal(mac.gap.x, 0, `${name}: the cap is on though nothing can run`);
    assert.ok(Math.hypot(mac.x.x - power.x.x, mac.y.x - power.y.x) < 24, name);
    assert.ok(mac.tilt.x < power.tilt.x && mac.tilt.x > phone.tilt.x, `${name}: between the two`);
  }
});

test("a permission that comes on turns it once: one or two at once, none for the first report, elsewhere or with less motion", () => {
  const TURN = Math.PI * 2;
  /** How many times it turned while this was learned. */
  const turns = (act, ...learned) => {
    const t = take(FLOORS.desktop, act, { ...FACTS, ready: true });
    run(t, 3);
    let n = 0;
    for (const allowed of learned) {
      const before = t.pill.roll.to;
      t.know({ ...t.facts, allowed });
      n += Math.round((t.pill.roll.to - before) / TURN);
      run(t, 3);
    }
    assert.equal(t.play(1 / 60).moving, false, "and comes to rest");
    assert.equal(t.pill.words, "Pill-E", "its name up");
    return n;
  };
  assert.equal(turns("mac", 0, 1), 1);
  assert.equal(turns("mac", 0, 2), 1, "two found at once");
  assert.equal(turns("mac", 0, 1, 2), 2);
  assert.equal(turns("mac", 2), 0, "on already as the screen opens");
  assert.equal(turns("mac", 2, 1), 0, "taken back");
  assert.equal(turns("phone", 0, 1), 0);
});

test("back within a moment of leaving the first screen: what is still on the page goes back from where it is, never put elsewhere", () => {
  for (const name of Object.keys(FLOORS)) for (const frames of [2, 6, 12, 18, 30, 60]) {
    const t = take(roomed(name, "meet"));
    run(t, 4);
    t.go("name");
    t.play(1 / 60);
    t.lay(roomed(name, "name"));
    for (let i = 0; i < frames; i++) t.play(1 / 60);
    t.go("meet");
    t.play(1 / 60);
    const were = t.others.map((c) => [c.x.x, c.y.x, seen(c, FLOORS[name])]);
    t.lay(roomed(name, "meet"));
    t.others.forEach((c, i) => were[i][2] && assert.deepEqual([c.x.x, c.y.x], were[i].slice(0, 2), `${name}, ${frames} frames on: ${c.finish.id} jumped`));
    run(t, 4);
    const rest = take(roomed(name, "meet"));
    run(rest, 4);
    t.others.forEach((c, i) => assert.ok(Math.hypot(c.x.x - rest.others[i].x.x, c.y.x - rest.others[i].y.x) < 1, `${name}, ${frames} frames on: ${c.finish.id} is back where it was`));
  }
});

/** Connecting, from the first screen, as far as `link`: each step looked at, the room laid out again a frame after the move. */
const joining = (name, each = () => {}) => {
  const t = take(roomed(name, "meet"));
  run(t, 4);
  const look = () => {
    const all = [t.pill, t.twin, ...t.others].filter((c) => seen(c, FLOORS[name]));
    let gap = Infinity;
    for (let i = 0; i < all.length; i++) for (let j = 0; j < i; j++) gap = Math.min(gap, between(all[i], all[j]));
    each(gap);
  };
  t.go("join");
  t.play(1 / 60);
  t.lay(roomed(name, "join"));
  return { t, to: (link, secs = 2) => (link && t.know({ ...t.facts, link }), run(t, secs, look)), back: () => (t.go("meet"), t.play(1 / 60), t.lay(roomed(name, "meet")), run(t, 4, look)) };
};
const JOINS = { nothing: [], asked: ["near"], decided: ["near", "held"], called: ["near", "held", "off"], landed: ["near", "held", "on"], unsaved: ["near", "held", "on", "off"] };

test("connecting, landing and back, at any point of it: no capsule goes through another, with the room made another size", () => {
  for (const name of Object.keys(FLOORS))
    for (const [what, links] of Object.entries(JOINS)) {
      const gaps = [];
      const j = joining(name, (g) => gaps.push(g));
      j.to(null, 2);
      for (const link of links) j.to(link);
      assert.ok(Math.min(...gaps) > -1, `${name}, ${what}: ${Math.min(...gaps).toFixed(1)}px`);
      gaps.length = 0;
      j.back();
      assert.ok(Math.min(...gaps) > -1, `${name}, ${what}, back: ${Math.min(...gaps).toFixed(1)}px`);
      const rest = take(roomed(name, "meet"));
      run(rest, 4);
      [j.t.pill, ...j.t.others].forEach((c, i) => assert.ok(Math.hypot(c.x.x - [rest.pill, ...rest.others][i].x.x, c.y.x - [rest.pill, ...rest.others][i].y.x) < 1, `${name}, ${what}: ${c.finish.id} is where it was`));
      assert.ok(!seen(j.t.twin, FLOORS[name]), `${name}, ${what}: the other one is gone`);
      assert.equal(j.t.play(1 / 60).moving, false, `${name}, ${what}: at rest`);
    }
});

test("back within a moment, before it has moved over: no nearer to each other than on the way back from the phone's screen", () => {
  /** The least gap on the way back from `act`, left `secs` after it was asked for. */
  const hasty = (name, act, secs) => {
    const t = take(roomed(name, "meet"));
    run(t, 3);
    const to = (a, s, each) => (t.go(a), t.play(1 / 60), t.lay(roomed(name, a)), run(t, s, each));
    to(act, secs);
    let gap = Infinity;
    to("meet", 2.5, () => {
      const all = [t.pill, t.twin, ...t.others].filter((c) => seen(c, FLOORS[name]));
      for (let i = 0; i < all.length; i++) for (let j = 0; j < i; j++) gap = Math.min(gap, between(all[i], all[j]));
    });
    return gap;
  };
  for (const name of Object.keys(FLOORS))
    for (const secs of [0.05, 0.3, 0.6]) {
      const [join, phone] = [hasty(name, "join", secs), hasty(name, "phone", secs)];
      assert.ok(join >= Math.min(-1, phone) - 0.5, `${name}, after ${secs}s: ${join.toFixed(1)}px against ${phone.toFixed(1)}px`);
    }
});

test("the cap says how far connecting is: on while it leaves, off beside an empty place, nearer at each step, on once the other has landed", () => {
  for (const name of Object.keys(FLOORS)) {
    const j = joining(name);
    const { t } = j;
    j.to(null, 0.3);
    assert.equal(t.pill.gap.x, 0, `${name}: whole while the others leave`);
    assert.equal(t.vacant, false);
    j.to(null, 2);
    assert.equal(t.pill.words, "Studio Mac", `${name}: this device's own name`);
    const off = t.pill.gap.x;
    assert.ok(off > 0.4 && t.vacant, `${name}: ${off}`);
    j.to("near");
    assert.ok(Math.abs(t.pill.gap.x - 0.2) < 0.01, name);
    j.to("held");
    assert.ok(Math.abs(t.pill.gap.x - 0.1) < 0.01 && t.vacant, name);
    let shut = 0;
    t.pill.onShut = () => shut++;
    j.to("on", LANDS - 0.1);
    assert.ok(t.pill.gap.x > 0.05 && !shut, `${name}: not before the other is there`);
    j.to(null, 2);
    assert.deepEqual([t.pill.gap.x, shut, t.vacant], [0, 1, false], name);
    const seat = t.seat();
    assert.ok(Math.hypot(t.twin.x.x - seat.x, t.twin.y.x - seat.y) < 1 && t.twin.words === "Pill" && t.twin.fade.x > 0.99, `${name}: in its place`);
    // Called off after all: the cap goes back and the place is there again.
    j.to("off");
    assert.ok(t.pill.gap.x > 0.4 && t.vacant && !seen(t.twin, FLOORS[name]), name);
  }
});

test("opened at its address, or drawn flat: it stands where connecting ends up", () => {
  for (const name of Object.keys(FLOORS)) {
    const j = joining(name);
    j.to(null, 3);
    const straight = take(roomed(name, "join"), "join");
    run(straight, 1);
    const flat = take(roomed(name, "meet"));
    flat.still();
    flat.go("join");
    flat.lay(roomed(name, "join"));
    for (const [how, t] of [["by address", straight], ["flat", flat]]) {
      assert.ok(Math.hypot(t.pill.x.to - j.t.pill.x.to, t.pill.y.to - j.t.pill.y.to) < 0.5, `${name}, ${how}`);
      assert.ok(Math.abs(t.pill.gap.to - j.t.pill.gap.to) < 0.001 && t.vacant, `${name}, ${how}`);
      assert.equal(t.pill.says, "Studio Mac", `${name}, ${how}`);
      t.know({ ...t.facts, link: "on" });
      if (how === "flat") assert.deepEqual([t.pill.gap.to, t.twin.x.to], [0, t.seat().x], `${name}: at once where it ends`);
    }
  }
});

test("setting up after connecting was left: the second one is the phone's again", () => {
  const j = joining("desktop");
  j.to(null, 2);
  j.back();
  j.t.go("phone");
  j.t.know({ ...j.t.facts, paired: true });
  run(j.t, 3);
  const seat = j.t.seat();
  assert.ok(j.t.twin.words === "Pill-E" && Math.hypot(j.t.twin.x.x - seat.x, j.t.twin.y.x - seat.y) < 1 && j.t.twin.fade.x > 0.99);
  assert.equal(j.t.pill.gap.x, 0);
});
