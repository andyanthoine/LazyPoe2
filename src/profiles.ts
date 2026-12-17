// Build profiles (Options → Build profiles): used by the map check and the item check. Stored in
// the map check settings, where they were first added.

import { activeProfile, withProfile } from "./item/map-check";
import { NO_RULES, type ItemRules } from "./item/item-rules";
import { updateSettings, type Settings } from "./settings";

/** The active profile's item rules, or undefined when the item check is off. */
export function profileRules(settings: Settings | null | undefined): ItemRules | undefined {
  if (!settings?.mapCheck || settings.itemCheck?.enabled === false) return undefined;
  return activeProfile(settings.mapCheck).items ?? NO_RULES;
}

/** Saves the active profile's item rules over the settings as they are now; returns them. */
export function saveProfileRules(rules: ItemRules): Promise<Settings> {
  // Serialised through the shared settings queue: typing a tier saves at each keystroke.
  return updateSettings((fresh) => {
    const profile = activeProfile(fresh.mapCheck);
    return { ...fresh, mapCheck: withProfile(fresh.mapCheck, { ...profile, items: rules }) };
  });
}
