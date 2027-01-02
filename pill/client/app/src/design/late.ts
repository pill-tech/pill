// The sheets nothing on the first screen is drawn by: every rule in them asks for a class only a later screen draws
// (`boot-budget.test.mjs` reads both and says so). They stand among main.tsx's, in the places `chunks.ts` (`CASCADE`)
// gives them, and come once, with the first part of the app that comes after its first screen (`kit/later.tsx`), so no
// later screen is ever drawn without them. What is drawn with no app round it asks for them itself (main.tsx).

// The ask card in a thread, the boards' own: every rule of it is held to `.th .ask`.
import "./ask.css";
import "./memory.css";
import "./accounts.css";
import "./places2.css";
// Settings' own three, but for what the first screen has of them (first-under-settings.css, first-over-settings.css).
import "./settings2.css";
import "./settings-fix.css";
import "./r5b-ops.css";
// An outcome's and a task's, but for what the first screen has of it (first-under-ledger.css).
import "./outcome-ledger.css";
import "./r5a-settings.css";
import "./r5a-assistant.css";
import "./r5b-accounts-usage.css";
import "./oauth-capture.css";
import "./high-contrast-later.css";
import "./asks-fixes.css";
import "./asks-pages.css";
import "./asks-blocks.css";
// A thread's work and times, but for the time itself, which Home's rows have too (first-thread-tools.css).
import "./thread-tools.css";
import "./roles.css";
import "./roles-ux.css";
import "./stepper.css";
import "./sender-name.css";
import "./entity-card.css";
import "./vault.css";
import "./vault-password.css";
import "./card-share.css";
import "./integrations.css";
// The vault's marks are Integrations' tiles, refined.
import "./vault-list.css";
import "./vault-item.css";
import "./connections.css";
import "./cards.css";
// Cards in their second design, over the first.
import "./cards2.css";
import "./high-contrast-rings-later.css";
import "./appimage.css";
import "./whats-new.css";
