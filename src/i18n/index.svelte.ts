import { en, type TranslationKey } from "./en";
import { fr } from "./fr";

export type ResolvedLanguage = "en" | "fr";

const dictionaries: Record<ResolvedLanguage, Record<TranslationKey, string>> = {
  en,
  fr,
};

function detectBrowserFallback(): ResolvedLanguage {
  if (typeof navigator !== "undefined" && navigator.language) {
    return navigator.language.toLowerCase().startsWith("fr") ? "fr" : "en";
  }
  return "en";
}

class I18nState {
  lang = $state<ResolvedLanguage>(detectBrowserFallback());

  setLanguage(next: ResolvedLanguage) {
    this.lang = next;
    if (typeof document !== "undefined") {
      document.documentElement.lang = next;
    }
  }

  get localeTag(): string {
    return this.lang === "fr" ? "fr-FR" : "en-US";
  }

  t(key: TranslationKey, params?: Record<string, string | number>): string {
    const template = dictionaries[this.lang][key] ?? en[key] ?? key;
    if (!params) return template;
    let out = template;
    for (const [k, v] of Object.entries(params)) {
      out = out.replaceAll(`{${k}}`, String(v));
    }
    return out;
  }
}

export const i18n = new I18nState();

export function t(
  key: TranslationKey,
  params?: Record<string, string | number>,
): string {
  return i18n.t(key, params);
}

export type { TranslationKey };
