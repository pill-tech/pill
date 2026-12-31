// New project's "Team & models" (project/NewProject.tsx) is folded each time the sheet opens. TEAM, put before what a wait
// reads of its roles, opens it: true once it is open, or where no sheet is up yet (what follows says so).

export const TEAM = `(() => { const t = document.querySelector('.u-sheet.np-sh .np-fold > .u-fold-t'); if (t && t.getAttribute('aria-expanded') !== 'true') t.click(); return true; })()`;
