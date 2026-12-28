/** Texts of the browser host itself: they appear before and beside the interface, which brings its own. */
import texts from './texts.json';
export type TextKey = keyof typeof texts.en;
export function language(): string {
  try {
    const stored = JSON.stringify(localStorage.getItem('deas.locale.v1') ?? '').match(/[a-z]{2}(-[A-Z]{2})?/)?.[0];
    const wanted = stored ?? navigator.language;
    return Object.keys(texts).find(name => name === wanted) ?? Object.keys(texts).find(name => name.slice(0, 2) === wanted.slice(0, 2)) ?? 'en';
  } catch { return 'en'; }
}
export const text = (key: TextKey): string => (texts as Record<string, Partial<typeof texts.en>>)[language()]?.[key] ?? texts.en[key];
