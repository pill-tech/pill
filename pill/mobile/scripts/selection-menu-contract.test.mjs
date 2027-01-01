// Cite and Add to vocabulary in the system's edit menu over words selected in the page: the web side
// (`platform/native.ts`), iOS (`MainViewController.swift`, `PillNativePlugin.swift`), Android (`SelectionToolbar.kt`,
// `MainActivity.kt`, `PillNativePlugin.kt`) and the method table (`README.md`) kept in step. Neither native side can be
// built here, so their sources are read.
//
//   node --test scripts/selection-menu-contract.test.mjs

import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { join, resolve } from "node:path";
import { swiftCode } from "./swift-source.mjs";

const MOBILE = resolve(import.meta.dirname, "..");
const read = (p) => readFileSync(join(MOBILE, p), "utf8");
const KT = "android/app/src/main/java/dev/pill/app";
const WEB = readFileSync(resolve(MOBILE, "../client/app/src/platform/native.ts"), "utf8");
const TYPES = readFileSync(resolve(MOBILE, "../client/app/src/platform/types.ts"), "utf8");
const README = read("README.md");
/** Comments out, strings kept: the names sent are strings. */
const code = (src) => src.replace(/\/\*[\s\S]*?\*\//g, "").replace(/(^|[^:"\\])\/\/[^\n]*/g, "$1");
const PLUGIN_SWIFT = code(read("ios/PillNativePlugin/PillNativePlugin.swift"));
const CONTROLLER_RAW = read("ios/App/App/MainViewController.swift");
const CONTROLLER = code(CONTROLLER_RAW);
const PLUGIN_KT = code(read(`${KT}/PillNativePlugin.kt`));
const ACTIVITY = code(read(`${KT}/MainActivity.kt`));
const TOOLBAR = code(read(`${KT}/SelectionToolbar.kt`));

/** The `{ … }` after the first match of `re`. */
const bodyOf = (src, re) => {
  const m = re.exec(src);
  assert.ok(m, String(re));
  let depth = 0;
  for (let i = src.indexOf("{", m.index + m[0].length - 1), j = i; j < src.length; j++) {
    if (src[j] === "{") depth++;
    else if (src[j] === "}" && --depth === 0) return src.slice(i, j + 1);
  }
  assert.fail(`no end: ${re}`);
};

test("the web, both apps and the table name one method, one event and two actions", () => {
  assert.match(WEB, /call\("setSelectionActions", \{ cite: cite === true, vocab: vocab === true \}\)\)\?\.supported === true/);
  assert.match(WEB, /listen\(plugin, "selectionAction"/);
  assert.match(TYPES, /interface SelectionActions \{\s*cite: boolean;\s*vocab: boolean;\s*\}/);
  assert.match(PLUGIN_SWIFT, /CAPPluginMethod\(name: "setSelectionActions", returnType: CAPPluginReturnPromise\)/);
  assert.match(PLUGIN_SWIFT, /@objc func setSelectionActions\(_ call: CAPPluginCall\)/);
  assert.match(PLUGIN_SWIFT, /notifyListeners\("selectionAction", data: \["action": action\]\)/);
  assert.match(PLUGIN_KT, /@PluginMethod\s+fun setSelectionActions\(call: PluginCall\)/);
  assert.match(PLUGIN_KT, /notifyListeners\("selectionAction", JSObject\(\)\.put\("action", action\)\)/);
  for (const [src, ok] of [[PLUGIN_SWIFT, /call\.resolve\(\["supported": true\]\)/], [PLUGIN_KT, /JSObject\(\)\.put\("supported", true\)/]]) assert.match(src, ok);
  for (const a of ["cite", "vocab"]) {
    assert.match(PLUGIN_SWIFT, new RegExp(`call\\.getBool\\("${a}"\\)`));
    assert.match(PLUGIN_KT, new RegExp(`call\\.getBoolean\\("${a}", false\\)`));
    assert.match(CONTROLLER, new RegExp(`selectionActionChosen\\("${a}"\\)`));
    assert.match(TOOLBAR, new RegExp(`const val ${a.toUpperCase()} = "${a}"`));
  }
  assert.match(README, /^\| `setSelectionActions` \| `\{ cite: boolean, vocab: boolean \}` \| `\{ supported: true \}`/m);
  assert.match(README, /`selectionAction` `\{ action: "cite" \| "vocab" \}`/);
});

test("both say the same words", () => {
  const strings = read("android/app/src/main/res/values/strings.xml");
  for (const [name, words] of [["cite", "Cite"], ["vocab", "Add to vocabulary"]]) {
    assert.match(strings, new RegExp(`<string name="selection_${name}">${words}</string>`));
    assert.match(CONTROLLER, new RegExp(`UICommand\\(title: NSLocalizedString\\("${words}", comment: "[^"]*"\\)`));
  }
});

test("iOS: the context menu alone, Cite first in the standard edit menu, by public API", () => {
  const build = bodyOf(CONTROLLER, /override func buildMenu\(with builder: UIMenuBuilder\) \{/);
  assert.match(build, /super\.buildMenu\(with: builder\)\s*guard builder\.system == \.context else \{ return \}/, "nothing before the guard but super");
  assert.match(build, /children: \[cite\]\), atStartOfMenu: \.standardEdit\)/);
  assert.match(build, /children: \[vocab\]\), afterMenu: \.standardEdit\)/);
  const can = bodyOf(CONTROLLER, /override func canPerformAction\(_ action: Selector, withSender sender: Any\?\) -> Bool \{/);
  assert.match(can, /return selectionActions\.cite \}/);
  assert.match(can, /return selectionActions\.vocab \}/);
  assert.match(can, /return super\.canPerformAction\(action, withSender: sender\)/);
  assert.match(bodyOf(CONTROLLER, /func offerSelectionActions\(_ next: SelectionActions\) \{/), /UIMenuSystem\.context\.setNeedsRebuild\(\)/);
  assert.doesNotMatch(swiftCode(CONTROLLER_RAW), /NSSelectorFromString|Selector\(\s*\(?"|UIMenuController/);
});

test("iOS: a menu iOS leaves out is opened, for a finger lifted before the words came, and never beside WebKit's own", () => {
  // A word pressed just long enough to select is selected after the finger is up, and WebKit then opens no menu.
  const offer = bodyOf(CONTROLLER, /func offerSelectionActions\(_ next: SelectionActions\) \{/);
  assert.match(offer, /let first = selectionActions == \.none\s*selectionActions = next/);
  assert.match(offer, /if first \{ missedMenu\?\.wordsSelected\(\) \} else if next == \.none \{ missedMenu\?\.wordsLetGo\(\) \}/);
  assert.match(CONTROLLER, /let missed = MissedEditMenu \{ \[weak self\] in self\?\.selectionActions != SelectionActions\.none \}\s*missed\.install\(on: webView\)\s*missedMenu = missed/);
  const missed = bodyOf(CONTROLLER, /final class MissedEditMenu: NSObject, WKUIDelegate, UIEditMenuInteractionDelegate \{/);
  assert.match(bodyOf(missed, /func wordsSelected\(\) \{/), /if touches\.lifted\(within: Self\.recent\) \{ look\(after: Self\.wait\) \}/);
  assert.match(missed, /touches\.onPress = \{ \[weak self\] in self\?\.look\(after: Self\.waitFromLift\) \}/);
  // A menu WebKit opened for this press, never one still taken for open: the page under it may go with no word of it.
  assert.match(missed, /turn == mine && touches\.lifted\(within: Self\.recent\) && openedAt < touches\.beganAt/);
  assert.match(bodyOf(missed, /willPresentEditMenuWithAnimator animator: any UIEditMenuInteractionAnimating\) \{/), /openedAt = ProcessInfo\.processInfo\.systemUptime\s*menu\.dismissMenu\(\)/);
  // Looked at after the wait, and again once the page has said where the words are: offered something, holding still, and new.
  const look = bodyOf(missed, /private func look\(_ mine: Int, last: CGRect\?, after wait: TimeInterval\) \{/);
  assert.equal(look.match(/self\.missing\(mine\)/g)?.length, 2);
  assert.match(look, /if let now, self\.offered\(\), Self\.same\(now, last\) \{\s*guard !Self\.same\(now, self\.before\) else \{ return \}/);
  // Closed as its words move or go.
  assert.match(bodyOf(missed, /private func follow\(\) \{/), /if Self\.same\(now, over\) \{ self\.follow\(\) \} else \{ self\.menu\.dismissMenu\(\) \}/);
  assert.match(bodyOf(missed, /func wordsLetGo\(\) \{/), /menu\.dismissMenu\(\)/);
  // Capacitor's UI delegate (its alerts, camera and new windows) still hears everything.
  assert.match(missed, /forward = webView\.uiDelegate\s*webView\.uiDelegate = self/);
  assert.match(bodyOf(missed, /override func responds\(to aSelector: Selector!\) -> Bool \{/), /forward\?\.responds\(to: aSelector\)/);
  assert.match(bodyOf(missed, /override func forwardingTarget\(for aSelector: Selector!\) -> Any\? \{/), /return forward \}/);
  // A finger's or a pen's alone: a trackpad selects words with no menu, as anywhere in iPadOS.
  const watch = bodyOf(CONTROLLER, /private final class TouchWatch: UIGestureRecognizer, UIGestureRecognizerDelegate \{/);
  assert.match(watch, /allowedTouchTypes = \[UITouch\.TouchType\.direct, \.pencil, \.indirectPointer\]/);
  // A pointer's press is heard only to forget the finger's lift before it.
  assert.match(bodyOf(watch, /shouldReceive touch: UITouch\) -> Bool \{/), /guard touch\.type == \.indirectPointer else \{ return true \}\s*liftedAt = nil\s*return false/);
  // Only a touch that selects words counts as lifted: a still press or a double tap, never a tap or a scroll.
  const lift = bodyOf(watch, /private func lift\(_ touches: Set<UITouch>\) \{/);
  assert.match(lift, /let pressed = still != nil && now - beganAt >= Self\.press\s*let tappedAgain = still != nil && touches\.contains \{ \$0\.tapCount > 1 \}\s*liftedAt = pressed \|\| tappedAgain \? now : nil\s*if pressed \{ onPress\?\(\) \}/);
  assert.equal(watch.match(/liftedAt = (?!nil)/g)?.length, 1);
  for (const off of ["cancelsTouchesInView", "delaysTouchesBegan", "delaysTouchesEnded"]) assert.match(watch, new RegExp(`${off} = false`));
});

test("both forget what was offered as the page goes, and iOS as the app leaves the front", () => {
  assert.match(PLUGIN_SWIFT, /MainFrameNavigationWatch\(before: webView\.navigationDelegate\) \{ \[weak self\] in\s*self\?\.signInPageLeft\(\)\s*self\?\.offerSelectionActions\(\.none\)/);
  assert.match(PLUGIN_SWIFT, /#selector\(resigningActive\(_:\)\), name: UIApplication\.willResignActiveNotification/);
  assert.match(bodyOf(PLUGIN_SWIFT, /func resigningActive\(_ note: Notification\) \{/), /offerSelectionActions\(\.none\)/);
  for (const re of [/override fun onPageStarted\(webView: WebView\) \{/, /override fun onRenderProcessGone\([^)]*\): Boolean \{/, /override fun handleOnDestroy\(\) \{/]) assert.match(bodyOf(PLUGIN_KT, re), /offerSelectionActions\(SelectionActions\.NONE\)/, String(re));
});

test("Android: the floating toolbar alone, told before it closes", () => {
  const started = bodyOf(ACTIVITY, /override fun onActionModeStarted\(mode: ActionMode\?\) \{/);
  assert.match(started, /super\.onActionModeStarted\(mode\)\s*if \(mode == null \|\| mode\.type != ActionMode\.TYPE_FLOATING\) return/);
  assert.match(bodyOf(ACTIVITY, /override fun onActionModeFinished\(mode: ActionMode\?\) \{/), /selectionToolbar\.finished\(\)/);
  assert.match(TOOLBAR, /chosen\(action\)\s*mode\.finish\(\)/);
  assert.match(TOOLBAR, /R\.id\.selection_cite, R\.string\.selection_cite, 0, MenuItem\.SHOW_AS_ACTION_ALWAYS, CITE/);
  assert.match(TOOLBAR, /R\.id\.selection_vocab, R\.string\.selection_vocab, Menu\.CATEGORY_SECONDARY, MenuItem\.SHOW_AS_ACTION_IF_ROOM, VOCAB/);
  const ids = read("android/app/src/main/res/values/ids.xml");
  for (const id of ["selection_cite", "selection_vocab"]) assert.match(ids, new RegExp(`<item name="${id}" type="id" />`));
});
