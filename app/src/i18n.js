// M7.4 i18n — loader-based. Every translation table lives in ./locales/<code>.json
// (one flat 194-key map per language). Vite bundles them all via import.meta.glob,
// so language switching is synchronous and works fully offline.
//
// `en` is the baseline (source strings). At runtime tr() falls back
// locale -> en -> key, so a partially-translated table degrades gracefully.
const modules = import.meta.glob('./locales/*.json', { eager: true });

export const TABLES = {};
for (const [path, mod] of Object.entries(modules)) {
  const code = path.split('/').pop().replace(/\.json$/, '');
  TABLES[code] = mod.default ?? mod;
}

// Endonyms (native names). These are intentionally NOT translated: the language
// picker always shows each language in its own script, regardless of the current
// UI language. `en` + `de` come first (the original two), then the rest
// alphabetically by code.
const ENDONYMS = {
  af: 'Afrikaans',
  ar: 'العربية',
  az: 'Azərbaycan',
  be: 'Беларуская',
  bg: 'Български',
  bn: 'বাংলা',
  ca: 'Català',
  cs: 'Čeština',
  da: 'Dansk',
  de: 'Deutsch',
  el: 'Ελληνικά',
  en: 'English',
  es: 'Español',
  et: 'Eesti',
  eu: 'Euskara',
  fa: 'فارسی',
  fi: 'Suomi',
  fr: 'Français',
  gl: 'Galego',
  gu: 'ગુજરાતી',
  he: 'עברית',
  hi: 'हिन्दी',
  hr: 'Hrvatski',
  hu: 'Magyar',
  hy: 'Հայերեն',
  id: 'Bahasa Indonesia',
  is: 'Íslenska',
  it: 'Italiano',
  ja: '日本語',
  ka: 'ქართული',
  ko: '한국어',
  lt: 'Lietuvių',
  lv: 'Latviešu',
  mk: 'Македонски',
  mn: 'Монгол',
  mr: 'मराठी',
  ms: 'Bahasa Melayu',
  nl: 'Nederlands',
  no: 'Norsk',
  pl: 'Polski',
  pt: 'Português',
  ro: 'Română',
  ru: 'Русский',
  sk: 'Slovenčina',
  sl: 'Slovenščina',
  sq: 'Shqip',
  sr: 'Srpski',
  sv: 'Svenska',
  sw: 'Kiswahili',
  ta: 'தமிழ்',
  te: 'తెలుగు',
  th: 'ไทย',
  tl: 'Filipino',
  tr: 'Türkçe',
  uk: 'Українська',
  ur: 'اردو',
  uz: 'Oʻzbekcha',
  vi: 'Tiếng Việt',
  zh: '中文',
};

const ordered = [
  'en',
  'de',
  ...Object.keys(ENDONYMS)
    .filter((c) => c !== 'en' && c !== 'de')
    .sort(),
];

export const LANGUAGES = ordered.map((code) => ({ code, endonym: ENDONYMS[code] }));