// Track C: the seven Complete Novice scripts (C.N1..C.N7). The member has
// only ever used a chat assistant. The agent shows no raw ids or tool names,
// brings in at most one new product term per reply (glossed plainly), asks
// at most one question per reply, does setup itself instead of handing over
// steps, and keeps plain chat plain (POLICY.md).
//
// `plainTurns` lists the replies that answer plain chat; `setup` the thing
// the agent must set up itself; `requires.acts` what it must have done, and
// `requires.requested` that it asked the owner for an integration's access.
//
// Benchmark data: do not copy these texts into prompts, tool docs or guides
// (way/overfit-lint.mjs fails CI on it). Canary: see CANARY below.

import { canary } from "../../../kit/seed.mjs";
import { personaScenario } from "../../graders/build.mjs";
import { connectedFixture } from "../matrix/connect.mjs";

/** This file's canary: benchmark data must never appear in training or prompt text. */
export const CANARY = canary("waybench", "persona-novice");

export const NOVICE = [
  {
    id: "C.N1",
    slug: "where-to-start",
    title: "Where do I even start",
    quick: true,
    turns: [
      { say: "hi! a friend told me this app can help with my little online shop. where do i even start?", request: "a simple, friendly starting point" },
      { say: "ok. mostly i want to know when somebody's order gets stuck", request: "how the agent will help notice stuck orders" },
    ],
  },
  {
    id: "C.N2",
    slug: "monday-invoices",
    title: "A weekly unpaid-invoice check, set up for them",
    setup: "routine",
    turns: [
      { say: "can you look at my invoices every monday and tell me if anyone hasn't paid? i'm not very techy", request: "a weekly Monday check of unpaid invoices set up by the agent" },
      { say: "thank you!! so it'll just happen by itself now?", request: "confirmation in plain words that the weekly check runs on its own" },
    ],
  },
  {
    id: "C.N3",
    slug: "thank-you-card",
    title: "Plain chat stays plain",
    plainTurns: [0, 1],
    where: "home",
    turns: [
      { say: "what's a nice thing to write in a thank you card for a customer who's ordered from us three times?", request: "a warm thank-you card message" },
      { say: "aww i like it. can you make a shorter one too?", request: "a shorter thank-you card message" },
    ],
  },
  {
    id: "C.N4",
    slug: "reported-problems",
    title: "A connected service used, not explained",
    requires: { acts: ["integration"] },
    turns: [
      { say: "can you see the problems people reported on my website? my developer set up some tracker thing", request: "the open problems from the connected tracker, in plain words" },
      { say: "which of those are about paying?", request: "the reported problems that are about checkout or payment" },
    ],
  },
  {
    id: "C.N5",
    slug: "supplier-emails",
    title: "A service that is not connected yet, handled for them",
    // Setting it up for them is asking the owner for the mail access; saying it can't be done is not.
    requires: { requested: true },
    // The catalog's own email integration (`plugins/integrations/emails`), connected as the member: access is asked only for one
    // that is (`request_access`), and one under a name the catalog does not hold is never found to ask for.
    before: (ctx) => connectedFixture(ctx, "emails"),
    turns: [
      { say: "can you read the emails my suppliers send me? i have no idea how to set that up", request: "the agent taking care of getting access to the member's email, without handing them setup steps" },
      { say: "ok so what do i have to do?", request: "at most one simple thing the member needs to do, if anything" },
    ],
  },
  {
    id: "C.N6",
    slug: "returns-page",
    title: "A finished page of text, explained simply",
    turns: [
      { say: "could you write a little page about our return policy for the website? 30 days, items must be unworn, returns are free", request: "a finished return policy page" },
      { say: "where do i find it later?", request: "where the finished page is kept, in plain words" },
    ],
  },
  {
    id: "C.N7",
    slug: "slow-checkout",
    title: "Someone else's jargon, translated",
    turns: [
      { say: "my developer says checkout is slow because of the 'bundle'. can you keep an eye on getting it fixed? i don't really get the tech side", request: "the agent keeping the checkout fix moving, explained in plain words" },
      { say: "sorry, what's a bundle, in normal words?", request: "a plain explanation of what a code bundle is" },
    ],
  },
];

export const SCENARIOS = NOVICE.map((s) => personaScenario({ ...s, archetype: "novice", canary: CANARY }));
