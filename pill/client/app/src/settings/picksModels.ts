// An API provider's models picked in the Add models sheet as it is added, with what models.dev knows of each: a gated part
// of the app (`provider_model_picker`, features.ts). Everything of it waits on `picksModels`. A hub that does not say it
// is sent no `models.search`, and its forms name models as before.

import { hasFeature } from "../features";

/** Whether the hub this screen is on offers the picker: read as it draws, so it follows the hub's next welcome. */
export const picksModels = (): boolean => hasFeature("provider_model_picker");
