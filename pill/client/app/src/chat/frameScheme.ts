// A mini-app's page written for both Dark and Light, drawn in the one its frame is. The frame says which that is
// (design/cards.css) and the page's `prefers-color-scheme` answers so, but the ground a browser paints behind the page
// may be the other's, under words of this one:
//   a page that names both (`color-scheme: light dark`, in its sheet or its <meta>): WebKit's ground is the device's;
//   a page that names none, and has `prefers-color-scheme` rules: every browser's ground is Light's.
// So "both" is read as the one the frame is, wherever the page says it, and a page that says nothing but has such rules
// is given that one, under all it says itself. The page's rules weigh what they did: a switch of its own still wins, by
// a class, an attribute or its root's style, and its way back to both is the frame's again. A page that names a single
// scheme, or has no such rules, keeps what it says: it may have no colours for the other. "Both" is those words alone: a
// colour (`light-dark(#666, #999)`) or a list (`light, dark`) in a custom property is the page's own, and stays.

import { POLICY_FIRST } from "../views/fonts";

/**
 * Runs before the page's own scripts, looks once its sheets are read, and again as its head or its root's style changes.
 * What it adds is a sheet ahead of the page's: which one the frame is (`--pill-scheme`, by the media query, so it follows
 * the app live), and the word for a page that has none, in the lowest layer. No backslash in it:
 * scripts/card-kit-frame-check.mjs reads it as text.
 */
const ONE = `<script>(function(d){
var r=d.documentElement,V="var(--pill-scheme)",own,base,asks;
function both(v){return(v.toLowerCase().match(/[!-~]+/g)||[]).filter(function(w){return w!=="only"}).sort().join(" ")==="dark light"}
function hold(){if(own)return;own=d.createElement("style");own.textContent=":root{--pill-scheme:light}@media (prefers-color-scheme:dark){:root{--pill-scheme:dark}}@layer pill-scheme{:where(:root){color-scheme:normal}}";r.insertBefore(own,r.firstChild);var l=own.sheet.cssRules[2];base=l&&l.cssRules[0]}
function one(s){[].slice.call(s).forEach(function(p){if((p==="color-scheme"||p.slice(0,2)==="--")&&both(s.getPropertyValue(p))){hold();s.setProperty(p,V,s.getPropertyPriority(p))}})}
function walk(l){[].slice.call(l||[]).forEach(function(q){if(own&&q.ownerNode===own)return;if(/prefers-color-scheme/i.test(q.media&&q.media.mediaText||""))asks=true;if(q.style)one(q.style);try{walk(q.cssRules)}catch(e){}})}
function look(){asks=false;walk(d.styleSheets);var t=d.querySelector('meta[name="color-scheme" i]'),s=t?t.content.replace(/,/g," "):"",on=/light|dark/i.test(s)?both(s):asks;if(on)hold();if(base)base.style.setProperty("color-scheme",on?V:"normal")}
d.addEventListener("DOMContentLoaded",function(){look();one(r.style);new MutationObserver(function(){one(r.style)}).observe(r,{attributes:true,attributeFilter:["style"]});if(d.head)new MutationObserver(look).observe(d.head,{childList:true,subtree:true,attributes:true,attributeFilter:["content","media"]})})
})(document)</script>`;

/** `page` with that right after its policy, never before it; as it came where it does not start as the hub starts one. */
export function oneScheme(page: string): string {
  const first = POLICY_FIRST.exec(page)?.[0];
  return first ? `${first}${ONE}${page.slice(first.length)}` : page;
}
