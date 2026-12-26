// The words a native select shows for its value (Select.tsx): a finger's frame draws them in the interface's 13px type
// over the select, whose own words are not painted (#19458).

export interface LabelledOption {
  value: string;
  name: string;
}

export interface SelectWords {
  value: string;
  options?: readonly LabelledOption[];
  groups?: readonly { options: readonly LabelledOption[] }[];
  none?: string;
  placeholder?: string;
  missing?: { value: string; name: string };
}

/**
 * What the native control draws for `value`: the option that holds it, found first and an option of `""` too (an
 * "All locations", an "Off"); else for an empty value the `none` choice or the placeholder; else the `missing` fallback
 * for a saved value no longer listed, then the placeholder; else nothing. `none` and the placeholder hold `""` and are
 * drawn before the options, so an ordinary option of `""` drawn after them is the one the control shows (#19458).
 */
export function selectedLabel(p: SelectWords): string {
  const v = p.value ?? "";
  const o = (p.options ?? []).find((x) => x.value === v) ?? (p.groups ?? []).flatMap((g) => g.options).find((x) => x.value === v);
  if (o) return o.name;
  if (!v) return p.none ?? p.placeholder ?? "";
  if (p.missing && p.missing.value === v) return p.missing.name;
  return p.placeholder ?? "";
}
