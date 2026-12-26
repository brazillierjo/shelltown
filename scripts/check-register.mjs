// Checks that every catalog addresses the person in its language's one form of address (CONTRIBUTING.md, "Conventions"):
// French "vous", German "Sie", Spanish "tú", Italian "tu", Japanese です/ます, Korean 해요체, Chinese 你.
// It reads every catalog of the app and looks for markers of the other form. A marker is chosen so that it
// never matches a correct string: a hit is a slip, or a string that does not address the person (listed in ALLOWED, with
// its reason). It cannot see every slip (a French imperative such as "Ajoute" looks like the third person); review still reads.
// Run by `npm test` and by the pre-commit hook when a catalog changes.
//
//   node scripts/check-register.mjs            every language
//   node scripts/check-register.mjs fr de      only these languages
import { readFileSync, readdirSync } from 'node:fs';
import { resolve } from 'node:path';

const ROOT = resolve(import.meta.dirname, '..');
const LANGS = ['fr', 'de', 'es', 'it', 'ja', 'ko', 'zh'];
const LPROJ = { zh: 'zh-Hans' };

// Letters around a word: \b does not know accented letters.
const word = (w, flags = 'giu') => new RegExp(`(?<![\\p{L}\\p{N}])(?:${w})(?![\\p{L}\\p{N}])`, flags);

/** The markers of the wrong form, per language: [name, pattern]. */
const MARKERS = {
  fr: [
    ['tu, toi, te, ta, tes', word('tu|toi|te|ta|tes')],
    ['ton', /(?<![\p{L}\p{N}])(?<!(?:un|le|du|au|ce) )ton(?![\p{L}\p{N}])/giu], // "un ton plus direct" is a tone
    ["t'", /(?<![\p{L}\p{N}])t['’](?=\p{L})/giu],
    ['imperative with -moi', /(?<![\p{L}-])\p{L}+(?<!ez|es)-(?:moi|le-moi)(?![\p{L}-])/giu], // "dis-moi", not "dites-moi"
  ],
  de: [['du, dich, dir, dein…', word('du|dich|dir|dein|deine|deinen|deinem|deiner|deines')]],
  es: [
    ['usted', word('usted')], // "ustedes" is the neutral plural of "tú" (the app has no "vosotros"): a message to a team uses it
    ['third-person imperative', word('haga clic|elija|pulse|seleccione|introduzca|inténtelo|asegúrese|compruebe|vuelva a intentarlo')],
  ],
  // Not "clicchi", "verifichi", "digiti": they are also the tu present ("l'agente su cui clicchi").
  it: [
    ['Lei', /(?<!^|[.!?:]\s)(?<![\p{L}\p{N}])Lei(?![\p{L}\p{N}])/gu],
    ['third-person imperative', word('scelga|prema|faccia clic|inserisca')],
    ['Riprovi', /(?<![\p{L}\p{N}])Riprovi(?=[.!])/gu],
  ],
  // A sentence (it ends in 。, ！ or ？) in the plain style; a button in the dictionary form (「閉じる」) is a label, not a sentence.
  ja: [['plain style', /(?:である|だった|だ|ない|った|いた|たい|る)(?=[。！？])|だろう|じゃない/gu]],
  ko: [['합니다체', /[가-힣]니다(?![가-힣])|니다만|[가-힣]니까\?|습니까|십시오|하시오/gu]],
  zh: [['您', /您/gu]],
};

/** Strings that are not the interface speaking to the person: a marker there is right. By catalog, then key. */
const ALLOWED = [
  {
    catalog: 'engine',
    reason: "the person's own words to an agent in the demo",
    keys: ['demo.s0.1', 'demo.s0.12', 'demo.s0.15', 'demo.s1.1', 'demo.s1.9', 'demo.s2.1', 'demo.s2.4', 'demo.s2.7', 'demo.s3.1',
      'demo.s3.9', 'demo.s4.1', 'demo.s4.11', 'demo.s5.1', 'demo.s6.1', 'demo.s6.4', 'demo.s7.1', 'demo.s7.3', 'demo.s7.5',
      'demo.s8.1', 'demo.s8.9', 'demo.s9.1', 'demo.s9.5', 'demo.s10.1', 'demo.s10.7', 'demo.outbox.queued', 'demo.outbox.failed'],
  },
  {
    catalog: 'engine',
    reason: "the handover note, the feedback message and the setup request: pasted into a CLI as the person's message to the agent",
    keys: ['mcp.setup.prompt', 'handover.intro', 'handover.default.codex', 'handover.default.claude', 'handover.worktree_note', 'handover.new_worktree',
      'handover.none', 'handover.files_none', 'handover.files_more', 'handover.checks_none', 'handover.checks_more',
      'handover.partial', 'handover.open.question', 'handover.open.permission', 'handover.cut', 'handback.intro', 'handback.ask'],
  },
];

/** Must and must not match: guards the markers themselves (false positives are worse than a missed case). */
const SAMPLES = {
  fr: { bad: ['Tu peux relire.', "Je t'ai exporté le détail.", 'Pour ton cas', 'Dis-moi si tu veux.'],
    good: ['Dites-moi si vous voulez un ton plus direct.', 'Copiez-moi les dernières lignes.', 'Le tableau de bord'] },
  de: { bad: ['Wenn du willst', 'Für deinen Fall'], good: ['{dir}/: von {cli} gelesene Elemente', 'Wenn Sie möchten'] },
  es: { bad: ['Haga clic en Guardar.', 'Elija una carpeta.'], good: ['Haz clic en Guardar.', 'Elige una carpeta.', 'Nada cambia para ustedes hasta entonces.'] },
  it: { bad: ['Scelga una cartella.', 'Non archiviata. Riprovi.', 'Grazie a Lei'],
    good: ['Scegli una cartella.', "Va fino all'agente su cui clicchi.", 'Lei è pronta.'] },
  ja: { bad: ['保存できない。', 'これは例である。'], good: ['保存できません。', 'もう一度お試しください。', 'テストを1つ。', '閉じる'] },
  ko: { bad: ['저장했습니다.', '다시 시도하십시오.'], good: ['저장했어요.', '다시 시도하세요.', '없으니까 괜찮아요.'] },
  zh: { bad: ['需要您处理'], good: ['需要你处理'] },
};

/** Apple .strings: `"key" = "text";`, comments aside. */
const strings = (text) => {
  const out = {};
  const body = text.replace(/\/\*[\s\S]*?\*\//g, '').replace(/^\s*\/\/.*$/gm, '');
  const unescape = (s) => s.replace(/\\(.)/g, (_, c) => (c === 'n' ? '\n' : c));
  for (const m of body.matchAll(/"((?:[^"\\]|\\.)*)"\s*=\s*"((?:[^"\\]|\\.)*)"\s*;/g)) out[unescape(m[1])] = unescape(m[2]);
  return out;
};
/** Code, commands and placeholders are not words addressed to anyone. */
const prose = (text) => text
  .replace(/```[\s\S]*?```/g, ' ')
  .replace(/`[^`\n]*`/g, ' ')
  .replace(/\{\w+\}/g, ' ')
  .replace(/%(?:\d+\$)?[@dsf]|%\.\d+f/g, ' ');

/** Every catalog of a language: [catalog id, path, key → text]. */
const catalogs = (lang) => {
  const out = [];
  const json = (catalog, path) => out.push([catalog, path, JSON.parse(readFileSync(resolve(ROOT, path), 'utf8'))]);
  for (const domain of ['ui', 'page', 'frame']) json('web', `web/src/locales/${domain}/${lang}.json`);
  json('engine', `engine/shelltown-core/locales/${lang}.json`);
  for (const app of ['Host', 'Notch']) {
    const dir = `native/${app}/Resources/${LPROJ[lang] ?? lang}.lproj`;
    for (const file of readdirSync(resolve(ROOT, dir)).filter((f) => f.endsWith('.strings')).sort()) {
      out.push(['native', `${dir}/${file}`, strings(readFileSync(resolve(ROOT, dir, file), 'utf8'))]);
    }
  }
  return out;
};

const hits = (lang, text) => MARKERS[lang].flatMap(([name, re]) => [...prose(text).matchAll(re)].map((m) => ({ name, m })));

const asked = process.argv.slice(2);
const unknown = asked.filter((l) => !LANGS.includes(l));
if (unknown.length > 0) {
  console.error(`check-register: unknown language ${unknown.join(', ')} (known: ${LANGS.join(', ')})`);
  process.exit(2);
}
const langs = asked.length > 0 ? asked : LANGS;
const problems = [];

for (const lang of langs) {
  for (const s of SAMPLES[lang].bad) if (hits(lang, s).length === 0) problems.push(`markers of ${lang} miss the sample "${s}"`);
  for (const s of SAMPLES[lang].good) {
    for (const { name } of hits(lang, s)) problems.push(`marker "${name}" of ${lang} matches the correct sample "${s}"`);
  }
  for (const [catalog, path, table] of catalogs(lang)) {
    const allowed = new Set(ALLOWED.filter((a) => a.catalog === catalog).flatMap((a) => a.keys));
    for (const [key, text] of Object.entries(table)) {
      if (allowed.has(key)) continue;
      for (const { name, m } of hits(lang, text)) {
        const p = prose(text);
        const around = p.slice(Math.max(0, m.index - 25), m.index + m[0].length + 25).replace(/\s+/g, ' ').trim();
        problems.push(`${path}: ${key}: "${m[0]}" (${name}) in "…${around}…"`);
      }
    }
  }
}

if (problems.length > 0) {
  console.error(`check-register: ${problems.length} string(s) use the wrong form of address (CONTRIBUTING.md, Conventions):\n  ` +
    `${problems.join('\n  ')}\nFix the string, or, if it does not address the person, add its key to ALLOWED with the reason.`);
  process.exit(1);
}
console.log(`check-register: one form of address in ${langs.join(', ')}`);
