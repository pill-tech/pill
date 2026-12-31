// In the page: takes the rule that keeps the setup guide's flat capsules in their own colours in High Contrast out of its
// sheets, and gives how many went. Only before the guide opens: Chrome leaves some of the old colours on a capsule already
// drawn. Shared by onboarding-flow-browser.test.mjs and onboarding-flat-capsule-shots.mjs.
export const UNRULED = `(() => {
  let gone = 0;
  const walk = (of) => { for (let i = of.cssRules.length - 1; i >= 0; i--) { const r = of.cssRules[i]; if (r.selectorText === '.ofl-flat' && r.style.forcedColorAdjust === 'none') { of.deleteRule(i); gone++; } else if (r.cssRules?.length) walk(r); } };
  for (const s of document.styleSheets) walk(s);
  return gone;
})()`;
