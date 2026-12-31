// A share's approval ask as the hub's gate raises it (`crates/hub/src/cards/mod.rs`, `approval_ask`): for the tests and
// the pictures. `the_approval_ask_offers_its_choices_and_states_the_share` holds the hub to the same shape.

export function approvalAsk({ title = "December payroll", project = true, always = true, password = false, hidden = false, expires = "expires in 7 days", live = false, shows = "81.4 kg", ref = "3f9a2c" } = {}) {
  const scope = project ? "in this project" : "from your Assistant";
  return {
    title: live ? `Change the public link of "${title}"?` : `Share "${title}" as a public link?`,
    context: `An agent wants to ${live ? `change the public link of "${title}" (stat). It is already public.` : `share "${title}" (stat) as a public pill.link.`} It shows "${shows}". Card ref: ${ref}. Link: ${expires} \u00b7 password: ${password ? "on" : "off"} \u00b7 preview: ${hidden || password ? "hidden" : "shown"}. Anyone with the link can open it, and it is not end-to-end encrypted. Allow once to go ahead with this card alone; Always to stop being asked ${scope}; ${live ? "Keep in-app to take its link down; Decline to leave its link public as it is." : "Keep in-app to show it in Pill alone."}`,
    parts: [
      {
        id: "share",
        kind: "choice",
        question: live ? "Change this card's public link?" : "Share this card publicly?",
        options: [
          { id: "allow_once", label: "Allow once", consequence: live ? "The card's public link changes as asked." : "This card gets a public pill.link anyone with the link can open." },
          ...(always ? [{ id: "always", label: `Always allow public pill.link shares ${scope}`, consequence: "Turns on blanket approval: its agents share public links without asking." }] : []),
          { id: "in_app_only", label: "Keep in-app", consequence: live ? "Its public link is taken down: the card shows in Pill alone." : "The card shows in Pill alone, with no link." },
          { id: "decline", label: "Decline", consequence: live ? "Nothing changes: its link stays public as it is." : "Nothing is made." },
        ],
        recommended: "allow_once",
      },
    ],
  };
}

/** What `cards.approval` says of one, in one object: its terms, and whether the hub knows its card and used the answer. */
export const approvalTerms = ({ title = "December payroll", kind = "stat", days = 7, by = null, replaces = false, hidden = false, live = false, hours = null, known = live, used = false } = {}) => ({ title, kind, expires_in_days: days, ...(hours === null ? {} : { expires_in_hours: hours }), password: by, replaces_yours: replaces, preview_hidden: hidden || !!by, already_public: live, card_known: known, used });

/** The ask's one part as its row keeps it. */
export function approvalPart(opts) {
  const { id, recommended, ...spec } = approvalAsk(opts).parts[0];
  return { id, recommended, spec };
}
