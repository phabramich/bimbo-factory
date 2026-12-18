import de from './locales/de.json';
import es from './locales/es.json';
import fr from './locales/fr.json';
import ru from './locales/ru.json';
import zh from './locales/zh.json';

const names = { en: 'English', de: 'Deutsch', es: 'Español', fr: 'Français', ru: 'Русский', zh: '简体中文' };
type Language = keyof typeof names;
const catalogs: Record<Language, Partial<typeof ru>> = { en: {}, de, es, fr, ru, zh };
const storageKey = 'bimbo.factory.language';

function supported(tag: string | null): Language | undefined {
  const code = tag?.toLowerCase().split('-')[0];
  return Object.keys(names).find((key): key is Language => key === code);
}

function preference(): Language {
  const requested = supported(new URLSearchParams(location.search).get('lang'));
  if (requested) return requested;
  try {
    return supported(localStorage.getItem(storageKey)) ?? 'en';
  } catch {
    return 'en';
  }
}

export const language = preference();
document.documentElement.lang = language;
document.documentElement.dataset.viewerLanguage = language;

// Only static UI copy belongs in this catalog. Project content stays as authored.
export function tx(label: keyof typeof ru): string {
  return catalogs[language][label] ?? label;
}

export function languageSelect(): HTMLSelectElement {
  const select = document.createElement('select');
  select.id = 'language';
  select.setAttribute('aria-label', tx('Language'));
  for (const [code, name] of Object.entries(names)) {
    const option = new Option(name, code);
    option.lang = code;
    select.add(option);
  }
  select.value = language;
  select.addEventListener('change', () => {
    const url = new URL(location.href);
    url.searchParams.set('lang', select.value);
    try {
      localStorage.setItem(storageKey, select.value);
    } catch {
      // The URL still carries the preference when storage is disabled.
    }
    location.assign(url.href);
  });
  return select;
}
