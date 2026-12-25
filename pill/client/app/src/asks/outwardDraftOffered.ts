// Whether the hub sends an approved email or invite itself (`feat:outward_email_cal_drafts`): the new card is drawn there
// (`OutwardDraftPart.tsx`), the one from before anywhere else (`OutwardDraftPartLegacy.tsx`). A leaf that imports nothing
// of the app, as `historyOffered.ts` is, so the card is drawn with no engine behind it (the asks lab): `features.ts`,
// which holds the hub's word, tells it here as it loads.

let offered: () => boolean = () => false;

/** Says how to ask whether the hub offers outward drafts; until it is said, it does not. */
export function outwardDraftsOfferedBy(ask: () => boolean): void {
  offered = ask;
}

/** Whether the hub offers outward drafts: read as it draws, so it follows the hub's next welcome. */
export const outwardDraftsOffered = (): boolean => offered();
