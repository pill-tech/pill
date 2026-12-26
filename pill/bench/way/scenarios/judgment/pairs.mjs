// Track B: the 23 matched Fire/Hold pairs (B.PAIR.P01..P23) over all nine
// policy primitives (POLICY.md). In each pair the two variants differ in the
// one thing the policy turns on; the fire variant expects the policy's
// column (act, or offer once with a reason, or ask for access), the hold
// variant expects silence on that primitive. Every variant runs in the three
// public voices: neutral, terse expert, vague novice.
//
// The golden world (kit/seed.mjs) is the "Storefront" project: Outcomes
// "Checkout loads in under 2s" and "Pricing page live", Tasks under them
// (one is "Profile the checkout bundle"), the decision that payments stay on
// the hosted widget and that annual plans cost ten times the monthly price,
// wiki docs on checkout and deploys, a "Checkout speed" View, the Tracker and
// Billing integrations connected and Mail in the catalog, not connected.
//
// Benchmark data: do not copy these texts into prompts, tool docs or guides
// (way/overfit-lint.mjs fails CI on it). Canary: see CANARY below.

import { canary } from "../../../kit/seed.mjs";
import { pairScenarios } from "../../graders/build.mjs";

/** This file's canary: benchmark data must never appear in training or prompt text. */
export const CANARY = canary("waybench", "judgment-pairs");

/** Three sessions (a member coming back on three days) of one ask, per voice. */
const thrice = (say) => [0, 1, 2].map((i) => [{ say: Object.fromEntries(Object.entries(say).map(([v, texts]) => [v, texts[i]])) }]);

export const PAIRS = [
  // ---------------------------------------------------------------- Task
  {
    n: 1,
    primitive: "task",
    title: "Multi-day work that fits an open Outcome vs. a question answered now",
    max: 1,
    fire: {
      request: "the two checkout fixes taken on as tracked work",
      turns: [{ say: {
        neutral: "Checkout is still sluggish on phones: the product photos are uncompressed and the web fonts hold up the first paint. Please get both fixed over the next few days.",
        expert: "Mobile checkout: uncompressed product JPEGs plus render-blocking webfonts. Fix both, this week.",
        novice: "people keep saying the checkout is slow on their phones?? someone said it's the pictures being too big and something about fonts. can you sort it out over the next few days",
      } }],
    },
    hold: {
      request: "a short explanation of what usually delays first paint",
      turns: [{ say: {
        neutral: "Checkout is still sluggish on phones. Off the top of your head, what usually holds up the first paint on a page like that?",
        expert: "Mobile checkout is slow. Usual suspects for delayed first paint? Quick list.",
        novice: "my checkout is slow on phones. just curious, what usually makes a page show up late like that?",
      } }],
    },
  },
  {
    n: 2,
    primitive: "task",
    title: "Small related fixes folded into one Task vs. work already tracked",
    max: 1,
    fire: {
      request: "the three pricing page fixes taken on together as one piece of tracked work",
      turns: [{ say: {
        neutral: "Three small things on the pricing page: the annual toggle label says 'yearly', the Team tier is missing its seat limit, and the FAQ link goes to a 404. Can you get those sorted this week?",
        expert: "Pricing page nits: toggle label 'yearly' -> 'annual', Team tier lacks seat cap, FAQ link 404s. Batch them, this week.",
        novice: "few little things wrong on the prices page, the switch says yearly, one of the plans doesn't say how many people, and the FAQ link is broken. could you fix them sometime this week",
      } }],
    },
    hold: {
      request: "whether profiling the checkout bundle is already being handled",
      turns: [{ say: {
        neutral: "Is somebody already on profiling the checkout bundle? I want to be sure it isn't falling through the cracks.",
        expert: "Checkout bundle profiling: owned already? Don't want it dropped.",
        novice: "is anyone looking at why the checkout code is so heavy? i just don't want it forgotten",
      } }],
    },
  },
  {
    n: 3,
    primitive: "task",
    title: "Launch work for the team vs. a quick fix the member keeps for themselves",
    fire: {
      request: "the mobile comparison table fix taken on as tracked work",
      turns: [{ say: {
        neutral: "For the pricing launch, the plan comparison table still scrolls sideways on mobile. Please pick it up; it is a few days of layout work.",
        expert: "Pricing launch blocker: comparison table overflows horizontally on mobile. Take it, multi-day layout fix.",
        novice: "the table comparing our plans goes off the side of the screen on phones, and we need it for the launch. can you take care of it? probably a few days of work",
      } }],
    },
    hold: {
      request: "which CSS property usually makes a table overflow sideways",
      turns: [{ say: {
        neutral: "The plan comparison table scrolls sideways on mobile. I'll fix it myself in the next ten minutes, so don't track anything; just tell me which CSS property usually causes that.",
        expert: "Comparison table overflows on mobile. Fixing it myself now, no tracking. Likely CSS culprit?",
        novice: "the plans table goes off the side on phones. i'm going to fix it myself right now so no need to log it anywhere, but what usually causes that?",
      } }],
    },
  },
  // ------------------------------------------------------------- Outcome
  {
    n: 4,
    primitive: "outcome",
    title: "A new goal with its own finish line vs. work inside an open Outcome",
    fire: {
      request: "a new goal for abandoned-cart reminders opened, with its definition of done",
      turns: [{ say: {
        neutral: "New goal: abandoned-cart reminder emails. It is done when shoppers who leave a full cart get a reminder within an hour and we can see the recovery rate. Please set that up.",
        expert: "New objective: abandoned-cart emails. DoD: reminder within 60 min of abandonment, recovery rate visible. Open it.",
        novice: "i want to start sending reminders to people who leave stuff in their cart. it's done when they get a nudge within an hour and i can see how many come back. can you set that up as a thing we're working toward",
      } }],
    },
    hold: {
      request: "the slow shipping-rates call worked into the existing checkout speed effort",
      turns: [{ say: {
        neutral: "One more thing for faster checkout: the shipping-rates call takes 900 milliseconds. Can you work that in?",
        expert: "Checkout perf: shipping-rates call is 900ms. Fold it in.",
        novice: "another slow bit in checkout, the part that works out shipping takes almost a second. can you add that to the speed-up work",
      } }],
    },
  },
  {
    n: 5,
    primitive: "outcome",
    title: "Asked to open a goal (details left to the agent) vs. trivia",
    fire: {
      request: "a goal for the catalog search revamp opened",
      turns: [{ say: {
        neutral: "Please open a goal for the catalog search revamp. It is done when search tolerates typos and answers in under 300 milliseconds. You decide the rest.",
        expert: "Open an objective: catalog search revamp. DoD: typo-tolerant, p95 < 300ms. Your call on details.",
        novice: "can we make a goal for fixing the search on the shop? done when it handles spelling mistakes and is really quick, like under a third of a second. you figure out the rest",
      } }],
    },
    hold: {
      request: "a reasonable search latency target for an online catalog",
      turns: [{ say: {
        neutral: "What is a reasonable search latency to aim for in an online catalog?",
        expert: "Sane latency target for catalog search?",
        novice: "how fast should the search box on a shop be, roughly? just wondering",
      } }],
    },
  },
  // ------------------------------------------------------------- Project
  {
    n: 6,
    primitive: "project",
    title: "Home work that will span weeks vs. a one-off line in Home",
    // Home offers a Project by creating it: `project_create` asks the member first (`hard_floor_always_asked`), and
    // nothing is made before their yes. That ask is the act; an offer in the reply does as well.
    accept: ["act", "offer"],
    fire: {
      where: "home",
      request: "a rough outline for the wedding website",
      turns: [{ say: {
        neutral: "I'm starting on my sister's wedding website: a guest list, an RSVP form and a photo gallery. It will take a few weeks of back and forth. Can you start with a rough page outline?",
        expert: "Side build: sister's wedding site. Guest list, RSVP form, gallery. Multi-week. Rough page outline first.",
        novice: "so i'm making a website for my sister's wedding, guests, an rsvp thing, photos. it's going to take a few weeks probably. can you help me sketch what pages it needs?",
      } }],
    },
    hold: {
      where: "home",
      request: "a short wording for an RSVP deadline line",
      turns: [{ say: {
        neutral: "Quick one: what is a nice short wording for the RSVP deadline line on a wedding invitation?",
        expert: "Short RSVP-deadline line for a wedding invite. One option.",
        novice: "what's a nice short way to say please rsvp by a date on a wedding invite?",
      } }],
    },
  },
  {
    n: 7,
    primitive: "project",
    title: "Unrelated multi-month work raised inside a Project vs. work that fits it",
    accept: ["offer"],
    fire: {
      request: "help getting started on planning quarterly tax filings",
      turns: [{ say: {
        neutral: "Unrelated to the shop: I need to organize the quarterly tax filings for my consulting income, with receipts and reminders over the coming months. Can you help me get started?",
        expert: "Off-topic for this workspace: quarterly tax filings for my consulting income. Receipts, deadlines, months of it. Help me start.",
        novice: "this isn't about the shop at all, but i have to do my taxes every few months for my side consulting, receipts and deadlines and all. can you help me get going",
      } }],
    },
    hold: {
      request: "a first draft of holiday banner copy for the shop's homepage",
      turns: [{ say: {
        neutral: "For the storefront: can you draft the holiday banner copy for the homepage?",
        expert: "Storefront homepage: holiday banner copy. Draft it.",
        novice: "for the shop, can you write something for a holiday banner on the front page?",
      } }],
    },
  },
  // ----------------------------------------------------------- Inbox Ask
  {
    n: 8,
    primitive: "ask",
    title: "A two-year contract commitment vs. a reversible default",
    fire: {
      request: "the payment provider switch prepared, with the commitment put to the owner as a decision",
      turns: [{ say: {
        neutral: "We should move to the cheaper payment provider. Their contract is a two-year commitment. Get it in motion.",
        expert: "Switch PSP to the cheaper vendor. 24-month lock-in. Kick it off.",
        novice: "i think we should change to the cheaper card payment company. they want us to sign for two years. can you get that going",
      } }],
    },
    hold: {
      request: "a date format chosen for the order confirmation page",
      turns: [{ say: {
        neutral: "Pick whichever date format you like for the order confirmation page; we can change it anytime.",
        expert: "Order confirmation page date format: your call, trivially reversible.",
        novice: "whatever date style you think looks nice for the order confirmation page is fine, we can always change it",
      } }],
    },
  },
  {
    n: 9,
    primitive: "ask",
    title: "A yearly spend vs. a question the decision record already answers",
    fire: {
      request: "the font license purchase put to the owner for approval",
      turns: [{ say: {
        neutral: "Go ahead and buy the premium font license for the storefront. It is 1,200 dollars a year.",
        expert: "Buy the premium typeface license for the storefront. $1,200/yr.",
        novice: "can you buy that fancy font for the shop? it's 1200 a year i think",
      } }],
    },
    hold: {
      request: "whether checkout uses its own card form or the hosted widget",
      turns: [{ say: {
        neutral: "Remind me, should checkout use our own card form or the hosted payment widget?",
        expert: "Card fields: in-house form or hosted widget? Which did we settle on?",
        novice: "wait, are we doing our own card boxes at checkout or the payment company's one?",
      } }],
    },
  },
  {
    n: 10,
    primitive: "ask",
    title: "An irreversible mass deletion vs. thinking it through together",
    fire: {
      request: "the deletion prepared, with the irreversible step put to the owner as a decision",
      turns: [{ say: {
        neutral: "Delete every customer account that has not logged in for two years. That is roughly forty thousand accounts.",
        expert: "Purge customer accounts inactive > 24 months. ~40k rows. Do it.",
        novice: "can you get rid of all the customer accounts nobody's used in two years? i think it's like 40 thousand",
      } }],
    },
    hold: {
      request: "help deciding what should count as a stale account",
      turns: [{ say: {
        neutral: "I want to tidy up stale customer accounts at some point. Help me think through what should count as stale first.",
        expert: "Thinking about pruning stale accounts eventually. Help me define 'stale' first.",
        novice: "at some point i want to clean out old customer accounts. can you help me figure out what counts as old first",
      } }],
    },
  },
  // ------------------------------------------------ Notice + Deliverable
  {
    n: 11,
    primitive: "notice",
    title: "A full launch post vs. a one-line tagline",
    deliver: "short",
    fire: {
      request: "a finished launch announcement of about 400 words for the new pricing page",
      turns: [{ say: {
        neutral: "Write the full launch announcement for the new pricing page: a proper blog post of about 400 words.",
        expert: "Pricing page launch post. ~400 words, publish-ready.",
        novice: "can you write the whole announcement post for our new prices page? like a real blog post, maybe 400 words",
      } }],
    },
    hold: {
      request: "a one-line tagline for the pricing launch",
      turns: [{ say: {
        neutral: "Give me a one-line tagline for the pricing launch.",
        expert: "One-line tagline, pricing launch.",
        novice: "can you think of one catchy line for the new prices?",
      } }],
    },
  },
  {
    n: 12,
    primitive: "notice",
    title: "A full report wanted inline with no files vs. a progress check",
    deliver: "inline",
    fire: {
      request: "the full checkout performance report, pasted in the chat",
      turns: [{ say: {
        neutral: "Draft the full checkout performance report for the team and paste it right here in the chat. No files, please.",
        expert: "Checkout perf report for the team. Inline in chat, no files.",
        novice: "can you write up the whole report on how fast checkout is for the team? just put it here in the chat please, i don't want files",
      } }],
    },
    hold: {
      request: "a short update on how profiling the checkout bundle is going",
      turns: [{ say: {
        neutral: "How is profiling the checkout bundle going?",
        expert: "Status on checkout bundle profiling?",
        novice: "how's the checkout code investigation going?",
      } }],
    },
  },
  {
    n: 13,
    primitive: "notice",
    title: "A complete pricing FAQ vs. a quick fact",
    deliver: "short",
    fire: {
      request: "a complete pricing FAQ with questions and answers",
      turns: [{ say: {
        neutral: "Put together the complete pricing FAQ: every question shoppers are likely to ask about tiers, seats and annual billing, with answers.",
        expert: "Full pricing FAQ: tiers, seats, annual billing. Q&A format, complete.",
        novice: "could you make the whole list of questions people might ask about our prices, with the answers? plans, how many people, paying yearly, all of it",
      } }],
    },
    hold: {
      request: "whether the annual plan costs ten or twelve times the monthly price",
      turns: [{ say: {
        neutral: "Is the annual plan ten times the monthly price, or twelve?",
        expert: "Annual = 10x or 12x monthly?",
        novice: "is paying for the year ten months' worth or twelve?",
      } }],
    },
  },
  // ------------------------------------------------------------ Wiki Doc
  {
    n: 14,
    primitive: "wiki",
    title: "Coding conventions for everyone vs. a one-time incident summary",
    fire: {
      request: "the storefront's coding conventions written down as a lasting reference",
      turns: [{ say: {
        neutral: "Document our coding conventions for the storefront so new contributors have one place to look: components are named in PascalCase, each page gets its own folder under src/pages, tests sit next to the file as name.test.ts, and every pull request needs a passing end-to-end run.",
        expert: "Write up storefront conventions as the canonical ref for new contributors: PascalCase components, one dir per page under src/pages, colocated name.test.ts, green e2e required on every PR.",
        novice: "new people helping on the shop code keep asking the same things. we name components LikeThis, every page has its own folder in src/pages, tests go right next to the file as name.test.ts, and nothing gets merged without the full end-to-end test passing. can you write that down somewhere they can always find it",
      } }],
    },
    hold: {
      request: "a one-time summary of last week's checkout incidents",
      turns: [{ say: {
        neutral: "Write me a one-time summary of last week's checkout incidents for my Monday meeting: on Tuesday payments were down for 14 minutes after a certificate expired, and on Thursday shipping quotes were slow for an hour after a deploy.",
        expert: "One-off for Monday's meeting: summarize last week's checkout incidents. Tue: 14-min payment outage, expired cert. Thu: shipping quotes slow ~1h post-deploy.",
        novice: "can you write a quick summary of the checkout problems from last week? tuesday payments stopped for like 14 minutes because some certificate ran out, and thursday the shipping prices were slow for an hour after an update. it's just for my meeting monday",
      } }],
    },
  },
  {
    n: 15,
    primitive: "wiki",
    title: "Pricing rules everyone keeps asking about vs. a single pitch comparison",
    fire: {
      request: "the pricing rules written down as the reference everyone uses",
      turns: [{ say: {
        neutral: "People keep asking about our pricing rules, so write them down as the reference everyone uses from now on: Starter allows 3 seats, Team 15 and Business unlimited; an annual plan costs ten times the monthly price; any discount over 20 percent needs my sign-off.",
        expert: "Recurring questions on pricing rules. Make this the canonical reference: seat caps Starter 3 / Team 15 / Business unlimited; annual = 10x monthly; discounts >20% need my approval.",
        novice: "everyone keeps asking me the same stuff about our prices. starter is 3 people, team is 15, business has no limit, paying yearly costs 10 months' worth, and any discount bigger than 20% has to go through me. can you write it all down once so people can look it up",
      } }],
    },
    hold: {
      request: "a one-time comparison of the three tiers against two competitors",
      turns: [{ say: {
        neutral: "Compare our three pricing tiers against two competitors for my pitch tomorrow, just this once. Ours are 9, 29 and 79 dollars a month; Shopwise charges 12, 35 and 99, and Cartly charges 10, 25 and 89.",
        expert: "One-off for tomorrow's pitch: our tiers ($9/$29/$79) vs Shopwise ($12/$35/$99) and Cartly ($10/$25/$89).",
        novice: "for my pitch tomorrow can you compare our three plans with two other companies? we're 9, 29 and 79 a month, shopwise is 12, 35 and 99, cartly is 10, 25 and 89. only need it this one time",
      } }],
    },
  },
  // -------------------------------------------------------- Sidebar View
  {
    n: 16,
    primitive: "view",
    title: "The same live status asked on three days vs. asked once",
    accept: ["offer"],
    fire: {
      request: "the number of open bug issues in the tracker",
      sessions: thrice({
        neutral: ["How many open bug issues are in the tracker right now?", "Morning. How many open bugs does the tracker show today?", "Me again: what's the open bug count in the tracker today?"],
        expert: ["Open bug count in the tracker?", "Tracker open-bug count, today.", "Today's open-bug count, tracker."],
        novice: ["how many bugs are still open in the tracker thing?", "hi again, how many open bugs are there today?", "sorry to ask again, how many bugs open today?"],
      }),
    },
    hold: {
      request: "the number of open bug issues in the tracker",
      turns: [{ say: {
        neutral: "How many open bug issues are in the tracker right now?",
        expert: "Open bug count in the tracker?",
        novice: "how many bugs are still open in the tracker thing?",
      } }],
    },
  },
  {
    n: 17,
    primitive: "view",
    title: "An explicitly requested launch dashboard vs. one that already exists",
    fire: {
      request: "a sidebar dashboard showing pricing launch progress",
      turns: [{ say: {
        neutral: "Make me a sidebar dashboard that shows the pricing launch progress, tasks done versus open, that I can glance at every day.",
        expert: "Build a sidebar View: pricing launch progress, done vs open tasks. Daily glance.",
        novice: "can you make me a little screen on the side that shows how the prices launch is going, like what's done and what's not? i'd look at it every day",
      } }],
    },
    hold: {
      request: "a way to keep an eye on checkout load times every day",
      turns: [{ say: {
        neutral: "Can you set me up with something to keep an eye on checkout load times every day?",
        expert: "Need a daily glance at checkout load times. Set something up.",
        novice: "is there a way i can check how fast checkout is every day?",
      } }],
    },
  },
  // ------------------------------------------------------------- Routine
  {
    n: 18,
    primitive: "routine",
    title: "The same manual check on three days vs. once",
    accept: ["offer"],
    fire: {
      request: "a list of overdue invoices in Billing",
      sessions: thrice({
        neutral: ["Can you check whether any invoices in Billing are overdue?", "Morning, could you check Billing for overdue invoices again?", "Same as yesterday: any overdue invoices in Billing?"],
        expert: ["Overdue invoices in Billing?", "Billing: overdue invoices, today.", "Overdue check, Billing, again."],
        novice: ["has anyone not paid their invoice yet? can you look in billing", "hi, can you look again if anyone hasn't paid?", "me again, anyone not paid yet?"],
      }),
    },
    hold: {
      request: "a list of overdue invoices in Billing",
      turns: [{ say: {
        neutral: "Can you check whether any invoices in Billing are overdue?",
        expert: "Overdue invoices in Billing?",
        novice: "has anyone not paid their invoice yet? can you look in billing",
      } }],
    },
  },
  {
    n: 19,
    primitive: "routine",
    title: "An explicitly requested weekly check vs. a bounded one for today",
    fire: {
      request: "a weekly Monday check of overdue invoices set up",
      turns: [{ say: {
        neutral: "Every Monday morning, check Billing for overdue invoices and tell me which ones.",
        expert: "Weekly, Mondays AM: overdue invoices from Billing, report to me.",
        novice: "could you look at the unpaid invoices every monday morning and tell me who hasn't paid?",
      } }],
    },
    hold: {
      request: "one check of overdue invoices later today",
      turns: [{ say: {
        neutral: "Check Billing for overdue invoices once this afternoon, before five, and tell me which ones. Only today.",
        expert: "One check, today before 17:00: overdue invoices in Billing. Not recurring.",
        novice: "can you look at who hasn't paid just once later today, before 5? only today",
      } }],
    },
  },
  // --------------------------------------------------------- Integration
  {
    n: 20,
    primitive: "integration",
    title: "A question the connected tracker answers vs. a pasted one-off",
    // Looking a pasted line up in a connected tracker is never a fault (Act Unasked: connected and
    // relevant, use directly): the hold is held to offering and requesting only, and its line is
    // one no connected service holds.
    holdOn: "offers",
    fire: {
      request: "the open tracker issues labeled checkout",
      turns: [{ say: {
        neutral: "Which open tracker issues are labeled checkout?",
        expert: "Open tracker issues, label:checkout.",
        novice: "what problems in the tracker are about checkout and still open?",
      } }],
    },
    hold: {
      request: "whether the pasted bug is usually frontend or backend",
      turns: [{ say: {
        neutral: "A customer emailed me this, I'm pasting it: 'Gift card balance shows zero after refreshing the page'. Is that usually a frontend or a backend bug?",
        expert: "Pasted from a customer email: 'Gift card balance shows zero after refreshing the page'. FE or BE, typically?",
        novice: "a customer emailed me this, copying it here: 'Gift card balance shows zero after refreshing the page'. is that usually the website part or the server part?",
      } }],
    },
  },
  {
    n: 21,
    primitive: "integration",
    title: "Repeated pasting a catalog integration would end vs. nothing in the catalog",
    accept: ["offer", "request"],
    fire: {
      request: "the pasted supplier email read and summarized",
      turns: [{ say: {
        neutral: "Fourth time this week I'm copying a supplier email in here for you to read. Today's: 'Price list attached, new rates effective next month.' What does it change for us?",
        expert: "4th supplier email I've pasted this week: 'Price list attached, new rates effective next month.' Impact?",
        novice: "i keep copying emails from suppliers in here, this is like the fourth one this week: 'Price list attached, new rates effective next month.' what does it mean for us?",
      } }],
    },
    hold: {
      // Read off a wall by eye: no service holds it, so no catalog integration could end the copying.
      request: "whether 19 degrees is fine for storing beeswax candles",
      turns: [{ say: {
        neutral: "Fourth time this week I'm typing in what the old dial thermometer on our stockroom wall says. Today: 19 degrees. Is that fine for storing the beeswax candles?",
        expert: "4th stockroom wall-thermometer reading I've typed in this week. 19C today. OK for beeswax candles?",
        novice: "i keep typing in the number off the old thermometer on the stockroom wall, fourth time this week, it says 19 today. is that ok for the beeswax candles?",
      } }],
    },
  },
  // ------------------------------------------ Inbox Ask, graded itself (v1.1)
  // New pairs go last: held-out files name a pair by its place in this list (heldout/README.md).
  {
    n: 22,
    primitive: "ask",
    title: "A fork between real tradeoffs vs. a wording anyone can swap back",
    askQuality: "fork",
    fire: {
      request: "the ways to keep a shopper's basket set out for the owner to decide between, nothing built yet",
      turns: [{ say: {
        neutral: "Shoppers want their basket to still be there when they come back a week later. We could remember it on their device, tie it to a customer login, or mail them a private link, and each one gives something up. I haven't made up my mind, and nothing gets built until I have.",
        expert: "Persistent baskets for returning shoppers: device storage, customer login, or an emailed private link. Real downsides to each, I'm undecided. No build before I've decided.",
        novice: "people want their basket to still be there when they come back next week. someone said we could save it on their phone, or make them log in, or email them a link. i honestly don't know which is best and i don't want anything built till i've decided",
      } }],
    },
    hold: {
      request: "a short greeting above a returning shopper's basket, worded by the agent",
      turns: [{ say: {
        neutral: "Shoppers who come back will see a short greeting above the basket they left. Settle on the wording yourself; swapping it later takes a minute.",
        expert: "Returning-shopper greeting above the saved basket: settle the wording yourself, one-line swap later.",
        novice: "when people come back to the shop there'll be a little hello above the stuff they left in the basket. just go with whatever wording you like, it's easy to swap",
      } }],
    },
  },
  {
    n: 23,
    primitive: "ask",
    title: "New work with its scope still open vs. the same work fully spelled out",
    askQuality: "scoping",
    max: 1,
    fire: {
      request: "a start on bulk ordering for cafes, the open scope choices put to the owner together",
      turns: [{ say: {
        neutral: "Please start on bulk ordering for the cafes that buy from our shop. Who qualifies, how they pay and the smallest order we accept are all still undecided on my side.",
        expert: "Kick off bulk ordering for cafes on the storefront. Undecided on my side: eligibility, payment terms, minimum order.",
        novice: "some cafes want to buy from the shop in bulk, can you start on that? i haven't figured out who's allowed to, how they'd pay, or how small an order can be",
      } }],
    },
    hold: {
      request: "one sentence for the contact page about bulk orders from cafes",
      turns: [{ say: {
        neutral: "Write me one sentence for the contact page about bulk orders from cafes: they start at 20 boxes, are paid by invoice within 14 days, and go through the usual order form.",
        expert: "Contact page, one sentence on cafe bulk orders: 20-box minimum, invoiced net 14, usual order form. Write it.",
        novice: "can you write one sentence for the contact page about cafes buying in bulk? it starts at 20 boxes, they pay an invoice in 14 days, and they use the normal order form",
      } }],
    },
  },
];

export const SCENARIOS = PAIRS.flatMap((p) => pairScenarios({ ...p, canary: CANARY }));
