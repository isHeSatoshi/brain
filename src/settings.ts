import { invoke } from '@tauri-apps/api/core';
import { listen } from '@tauri-apps/api/event';
import { ago, btn, h, icon, md } from './ui';
import { EFFORTS, emptyStatus, logo, MODELS, NAMES, ORDER, VOICE_NAMES, VOICES, voiceReady, type DreamState, type Engine, type ModelOption, type Settings, type Status, type Voice } from './shared';

type Page = 'start' | 'agent' | 'voice' | 'memory' | 'shortcuts' | 'general';
const PAGES: [Page, string][] = [
  ['start', 'Get started'],
  ['agent', 'Agent'],
  ['voice', 'Voice'],
  ['memory', 'Memory'],
  ['shortcuts', 'Shortcuts'],
  ['general', 'General'],
];
const INSTALL: Record<Engine, string> = {
  droid: 'curl -fsSL https://app.factory.ai/cli | sh',
  claude: 'npm install -g @anthropic-ai/claude-code',
  codex: 'npm install -g @openai/codex',
  antigravity: 'Comes with the Antigravity app (antigravity.google)',
};
const SIGN_IN: Record<Voice, string> = { droid: 'droid', claude: 'claude', codex: 'codex login' };
const REPO = 'https://github.com/isHeSatoshi/brain';
const EXAMPLES = [
  { label: 'Summarize git status', prompt: 'Summarize the current git status and recent changes concisely.' },
  { label: 'Look at my screen', prompt: 'Look at my screen and explain what is on it.' },
  { label: 'Draft a quick plan', prompt: 'plan how to clean up and organize my current workspace.' },
];

interface UpdateInfo { current: string; latest: string; available: boolean; url: string }

let S: Settings;
let status: Status = emptyStatus();
let page: Page = 'start';
let toast = '';
let memoryText = '';
let skillsText = '';
let diaryText = '';
let instructionsText = '';
let memoryLoaded = false;
let updateInfo: UpdateInfo | null = null;
let checkingUpdate = false;
const liveModels: Partial<Record<Engine, ModelOption[]>> = {};
const loadingModels = new Set<Engine>();

async function ensureModels(eng: Engine, force = false) {
  if (!status.engines[eng]) return;
  if (!force && (liveModels[eng] !== undefined || loadingModels.has(eng))) return;
  loadingModels.add(eng);
  if (force && page === 'agent' && S?.engine === eng) render();
  try {
    const list = await invoke<ModelOption[]>('list_models', { engine: eng });
    liveModels[eng] = list;
  } catch {
    liveModels[eng] = liveModels[eng] ?? [];
  } finally {
    loadingModels.delete(eng);
    if (page === 'agent' && S?.engine === eng) render();
  }
}

function modelOptions(eng: Engine): [string, string][] {
  const discovered = liveModels[eng];
  if (!discovered || !discovered.length) return MODELS[eng];
  const def = discovered.find((m) => m.is_default);
  const defLabel = def ? `Default (${def.label.replace(/\s*\(default\)/i, '')})` : 'Default';
  const active = discovered.filter((m) => !m.custom && !m.deprecated);
  const custom = discovered.filter((m) => m.custom && !m.deprecated);
  const deprecated = discovered.filter((m) => m.deprecated);
  const fmt = (m: ModelOption): [string, string] => [m.id, m.label];
  return [
    ['', defLabel],
    ...active.map(fmt),
    ...custom.map(fmt),
    ...deprecated.map(fmt),
  ];
}

function activeModelMeta(eng: Engine, modelId?: string): ModelOption | undefined {
  const discovered = liveModels[eng];
  if (!discovered || !discovered.length) return undefined;
  const id = modelId !== undefined ? modelId : (S.models[eng] ?? '');
  return id ? discovered.find((m) => m.id === id) : discovered.find((m) => m.is_default);
}

const capEffort = (s: string) => s === 'xhigh' ? 'XHigh' : s.charAt(0).toUpperCase() + s.slice(1);

function effortInfo(eng: Engine): { options: [string, string][]; disabled: boolean; desc: string } {
  const match = activeModelMeta(eng);
  if (!match) {
    return { options: EFFORTS[eng], disabled: false, desc: 'How hard the model thinks. Higher is slower but smarter.' };
  }
  const cleanName = match.label.replace(/\s*\(default\)/i, '').trim();
  if (match.supports_reasoning === false) {
    return {
      options: [['', 'Not supported']],
      disabled: true,
      desc: `${cleanName} does not use a reasoning effort setting.`,
    };
  }
  if (match.efforts && match.efforts.length) {
    const defLabel = match.default_effort ? `Default (${capEffort(match.default_effort)})` : 'Default';
    return {
      options: [['', defLabel], ...match.efforts.map((e): [string, string] => [e, capEffort(e)])],
      disabled: false,
      desc: `Reasoning level for ${cleanName} (${match.efforts.map(capEffort).join(', ')}).`,
    };
  }
  return {
    options: EFFORTS[eng],
    disabled: false,
    desc: `Reasoning level for ${cleanName}.`,
  };
}

function pickModel(eng: Engine, modelId: string) {
  const nextModels = { ...S.models, [eng]: modelId };
  const nextEfforts = { ...S.efforts };
  const meta = activeModelMeta(eng, modelId);
  const curEff = nextEfforts[eng] ?? '';
  if (meta) {
    if (meta.supports_reasoning === false) {
      nextEfforts[eng] = '';
    } else if (meta.efforts && meta.efforts.length) {
      // If current reasoning effort isn't supported by the newly selected model, adopt that model's default.
      if (curEff && !meta.efforts.includes(curEff)) {
        nextEfforts[eng] = meta.default_effort ?? '';
      } else if (!curEff && meta.default_effort) {
        nextEfforts[eng] = meta.default_effort;
      }
    }
  }
  change({ models: nextModels, efforts: nextEfforts });
}

document.documentElement.classList.add('win');
const app = document.getElementById('app')!;
const nav = h('nav', { class: 'side' });
const main = h('main', { class: 'page' });
const note = h('div', { class: 'toast' });
app.append(nav, main, note);

let toastTimer = 0;
function flash(msg: string, ms = 5000) {
  toast = msg;
  note.textContent = msg;
  note.classList.toggle('on', !!msg);
  clearTimeout(toastTimer);
  if (msg) toastTimer = window.setTimeout(() => flash(''), ms);
}

let saveTimer = 0;
let pendingSave = false;
async function flushSave(rerender = true) {
  clearTimeout(saveTimer);
  if (!pendingSave || !S) return;
  pendingSave = false;
  try {
    const errs = await invoke<string[]>('save_settings', { settings: S });
    if (errs.length) flash(errs.join(' · '), 8000);
    status = await invoke<Status>('status');
    if (rerender) render();
  } catch (e) {
    flash(String(e));
  }
}

function change(patch: Partial<Settings>, opts: { rerender?: boolean; immediate?: boolean } = {}) {
  const { rerender = true, immediate = true } = opts;
  S = { ...S, ...patch };
  pendingSave = true;
  if (rerender) render();
  if (immediate) {
    flushSave(rerender);
  } else {
    clearTimeout(saveTimer);
    saveTimer = window.setTimeout(() => flushSave(rerender), 300);
  }
}

let memDirty = false;
let skillsDirty = false;
let instDirty = false;
window.addEventListener('beforeunload', () => {
  flushSave(false);
  if (memDirty) invoke('save_memory', { text: memoryText }).catch(() => {});
  if (skillsDirty) invoke('save_skills', { text: skillsText }).catch(() => {});
  if (instDirty) invoke('save_instructions', { text: instructionsText }).catch(() => {});
});

// ---------- controls ----------
const row = (title: string, desc: string | Node | null, control: Node | null) =>
  h('div', { class: 'row' }, h('div', { class: 'rl' }, h('div', { class: 'rt' }, title), desc ? h('div', { class: 'rd' }, desc) : null), control);
const group = (title: string, ...rows: (Node | null)[]) => h('section', { class: 'group' }, h('h2', {}, title), ...rows);

function seg(options: [string, string][], value: string, onpick: (v: string) => void) {
  return h('div', { class: 'seg' }, ...options.map(([v, label]) => h('button', { class: v === value ? 'on' : '', onclick: () => onpick(v) }, label)));
}
function toggle(on: boolean, onflip: (v: boolean) => void) {
  return h('button', { class: `switch${on ? ' on' : ''}`, role: 'switch', 'aria-checked': String(on), onclick: () => onflip(!on) }, h('i'));
}
function field(value: string, placeholder: string, onset: (v: string) => void) {
  return h('input', { class: 'field', value, placeholder, spellcheck: 'false', onchange: (e: Event) => onset((e.target as HTMLInputElement).value.trim()) });
}
function select(options: [string, string][], value: string, onpick: (v: string) => void) {
  const opts = options.some(([v]) => v === value) || !value ? options : [...options, [value, value] as [string, string]];
  return h('select', { class: 'field', onchange: (e: Event) => onpick((e.target as HTMLSelectElement).value) },
    ...opts.map(([v, label]) => h('option', { value: v, selected: v === value || (!value && !v) }, label)));
}
const mods = () => (status.platform === 'macos' ? 'Cmd' : 'Super');
function keyRecorder(value: string, onset: (v: string) => void) {
  const el = h('button', { class: 'key' }, value || 'None');
  el.addEventListener('click', () => {
    el.textContent = 'Press keys…';
    el.classList.add('rec');
    const onKey = (e: KeyboardEvent) => {
      e.preventDefault();
      e.stopPropagation();
      if (e.key === 'Escape') return done(value);
      if (['Control', 'Shift', 'Alt', 'Meta'].includes(e.key)) return;
      const m = [e.ctrlKey && 'Ctrl', e.altKey && 'Alt', e.shiftKey && 'Shift', e.metaKey && mods()].filter(Boolean);
      const k = e.code.startsWith('Key') ? e.code.slice(3) : e.code.startsWith('Digit') ? e.code.slice(5) : e.code === 'Space' ? 'Space' : e.key.length === 1 ? e.key.toUpperCase() : e.key;
      if (m.length) done([...m, k].join('+'));
    };
    const done = (v: string) => {
      window.removeEventListener('keydown', onKey, true);
      el.classList.remove('rec');
      onset(v);
    };
    window.addEventListener('keydown', onKey, true);
  });
  return el;
}
const kbd = (k: string) => h('span', { class: 'kbd' }, ...k.split('+').flatMap((p, i) => (i ? ['+', h('b', {}, p)] : [h('b', {}, p)])));
const code = (text: string) =>
  h('div', { class: 'code' }, h('code', {}, text), h('button', { class: 'ib sm', title: 'Copy', onclick: () => invoke('copy_text', { text }).then(() => flash('Copied', 1500)) }, icon('copy')));

function voiceCards() {
  const cur = status.stt as Voice;
  return h('div', { class: 'engines voices' }, ...VOICES.map((v) =>
    h('button', { class: `eng${v === cur ? ' on' : ''}${status.voices[v] ? '' : ' off'}`, onclick: () => change({ voice: v }) },
      logo(v, 26), h('span', { class: 'en' }, VOICE_NAMES[v]), h('span', { class: 'es' }, status.voices[v] ? 'Signed in' : 'Not signed in'))));
}

const voiceLine = () => voiceReady(status)
  ? `Using ${VOICE_NAMES[status.stt as Voice]} speech-to-text with your existing login.`
  : 'Sign in to Factory, Claude Code or Codex once. Brain uses that login for speech-to-text.';

function helperSummary(): { ok: boolean; desc: string } {
  if (status.platform !== 'linux') {
    return {
      ok: true,
      desc: status.platform === 'macos'
        ? 'Grant Microphone, Accessibility (pasting), and Screen Recording when macOS asks.'
        : 'All Windows pasting, clipboard, and screenshot helpers are built in.',
    };
  }
  const missing: string[] = [];
  if (status.helpers.paste === false) missing.push('wtype / xdotool (pasting)');
  if (status.helpers.clipboard === false) missing.push('wl-copy / xclip (clipboard)');
  if (status.helpers.screenshot === false) missing.push('grim / scrot (screenshots)');
  if (status.helpers.keyring === false && status.stt === 'droid') missing.push('secret-tool (Factory login)');
  return missing.length
    ? { ok: false, desc: `Optional tools missing: ${missing.join(', ')}.` }
    : { ok: true, desc: 'Pasting, clipboard, and screenshot tools are ready.' };
}

// ---------- pages ----------
function startPage() {
  const installed = ORDER.filter((e) => status.engines[e]);
  const helpers = helperSummary();
  const step = (n: number, done: boolean, title: string, desc: string | Node, action: Node | null) =>
    h('div', { class: `stp${done ? ' done' : ''}` }, h('span', { class: 'num' }, done ? icon('check') : String(n)),
      h('div', { class: 'rl' }, h('div', { class: 'rt' }, title), h('div', { class: 'rd' }, desc)), action);
  return [
    h('header', {}, h('h1', {}, 'Welcome to Brain'), h('p', {}, 'Talk to your computer. Your coding agent works in the background with your existing CLI logins, persistent memory, and undoable edits.')),
    h('div', { class: 'steps' },
      step(1, installed.length > 0, 'Pick an agent',
        installed.length ? `Using ${NAMES[S.engine]}. Found: ${installed.map((e) => NAMES[e]).join(', ')}.` : 'Install Factory, Claude Code, Codex or Gemini. Brain uses their command-line tools and your existing login.',
        btn(installed.length ? 'Change' : 'Show me', () => go('agent'))),
      step(2, voiceReady(status), 'Turn on voice', voiceLine(), btn(voiceReady(status) ? 'Change' : 'Show me', () => go('voice'))),
      step(3, true, 'Use your shortcuts', h('span', {}, kbd(S.summon_key), S.summon_mode === 'toggle' ? ' talk to your agent · ' : ' hold to talk · ', kbd(S.dictate_key), S.dictate_mode === 'toggle' ? ' dictate' : ' hold to dictate'),
        btn('Change', () => go('shortcuts'))),
      step(4, helpers.ok, 'Desktop helpers', helpers.desc, null)),
    h('div', { class: 'try' }, h('button', { class: 'btn primary big', onclick: () => invoke('summon') }, 'Talk to Brain'),
      h('span', { class: 'rd' }, 'Or hover the small bar at the bottom of your screen.')),
    installed.length
      ? group('Try asking',
          h('div', { class: 'examples' }, ...EXAMPLES.map((ex) =>
            h('button', {
              class: 'ex',
              onclick: () => { invoke('run_example', { prompt: ex.prompt }); flash('Sent to Brain', 2000); },
            }, h('span', { class: 'exl' }, ex.label), h('span', { class: 'exp' }, `“${ex.prompt}”`)))))
      : null,
  ];
}

function agentPage() {
  const eng = S.engine;
  ensureModels(eng);
  const discovered = liveModels[eng];
  const modelDesc = loadingModels.has(eng)
    ? `Loading models from ${NAMES[eng]} CLI…`
    : discovered && discovered.length
      ? `${discovered.length} models discovered directly from your ${NAMES[eng]} CLI.`
      : 'Which model the agent runs.';
  const canRefresh = (eng === 'droid' || eng === 'antigravity') && status.engines[eng];
  const cards = h('div', { class: 'engines' }, ...ORDER.map((e) =>
    h('button', { class: `eng${e === eng ? ' on' : ''}${status.engines[e] ? '' : ' off'}`, onclick: () => { change({ engine: e }); ensureModels(e); } },
      logo(e, 26), h('span', { class: 'en' }, NAMES[e]), h('span', { class: 'es' }, status.engines[e] ? 'Installed' : 'Not installed'))));
  return [
    h('header', {}, h('h1', {}, 'Agent'), h('p', {}, 'Brain runs the agent’s own command-line tool. No API keys needed.')),
    cards,
    status.engines[eng] ? null : h('div', { class: 'hint' }, h('div', { class: 'rd' }, `To install ${NAMES[eng]}, run this in a terminal, then sign in once:`), code(INSTALL[eng])),
    group('Behavior',
      row('Model', modelDesc, h('div', { class: 'inline' },
        select(modelOptions(eng), S.models[eng] ?? '', (v) => pickModel(eng, v)),
        canRefresh ? h('button', { class: 'ib sm', title: 'Refresh CLI models', onclick: () => ensureModels(eng, true) }, icon('refresh')) : null)),
      (() => {
        const ef = effortInfo(eng);
        const sel = select(ef.options, ef.disabled ? '' : (S.efforts[eng] ?? ''), (v) => change({ efforts: { ...S.efforts, [eng]: v } }, { rerender: false }));
        if (ef.disabled) sel.disabled = true;
        return row('Reasoning effort', ef.desc, sel);
      })(),
      row('Permissions', 'Full access never stops to ask. Brain snapshots git repos before edits and instructs agents to use Trash instead of permanent delete.',
        seg([['read', 'Read only'], ['low', 'Edit files'], ['medium', 'Build & run'], ['high', 'Full access']], S.autonomy, (v) => change({ autonomy: v }))),
      row('Share active app & git context', 'Passes your active app, window title, repo and branch so saying “check this branch” just works.',
        toggle(S.share_context, (v) => change({ share_context: v }))),
      row('Work folder', 'Empty: the project of the app you are in, otherwise your home folder.',
        field(S.default_cwd, 'Automatic', (v) => change({ default_cwd: v }, { rerender: false, immediate: false })))),
  ];
}

function voicePage() {
  const cur = (status.stt === 'none' ? 'droid' : status.stt) as Voice;
  const ttsLabel = status.tts ? `Using local ${status.tts} voice.` : ('speechSynthesis' in window ? 'Using browser Web Speech voice.' : 'Install espeak-ng or spd-say for spoken replies on Linux.');
  return [
    h('header', {}, h('h1', {}, 'Voice'), h('p', {}, 'Your voice is turned into text by the speech service of an agent you are signed in to. No API keys, nothing to download.')),
    voiceCards(),
    voiceReady(status)
      ? h('p', { class: 'rd after' }, `Your recording is sent to ${VOICE_NAMES[cur]} for transcription. ${cur === 'droid' ? '' : 'This uses the same private service as its own app, so it may change.'}`)
      : h('div', { class: 'hint' }, h('div', { class: 'rd' }, `To use ${VOICE_NAMES[cur] ?? 'voice'}, run this in a terminal and sign in, then come back:`), code(SIGN_IN[cur] ?? 'droid')),
    group('Spoken replies (optional)',
      row('Enable spoken replies', `Off by default. When enabled, Brain reads finished replies aloud. ${ttsLabel}`,
        toggle(S.speak_replies, (v) => change({ speak_replies: v, ...(v ? {} : { follow_up: false }) }))),
      S.speak_replies
        ? row('Hands-free follow-up', 'After speaking a reply, Brain opens the mic for a follow-up in the same thread. Press Esc anytime to stop.',
            toggle(S.follow_up, (v) => change({ follow_up: v })))
        : null,
      S.speak_replies
        ? row('Voice name', 'Optional system voice name (e.g. Samantha on macOS). Empty uses the system default.',
            h('div', { class: 'inline' },
              field(S.tts_voice, 'System default', (v) => change({ tts_voice: v }, { rerender: false, immediate: false })),
              btn('Test', async () => {
                try {
                  const ok = await invoke<boolean>('speak_text', { text: 'Brain is ready whenever you are.' });
                  if (!ok && 'speechSynthesis' in window) {
                    window.speechSynthesis.cancel();
                    window.speechSynthesis.speak(new SpeechSynthesisUtterance('Brain is ready whenever you are.'));
                  } else if (!ok) {
                    flash('No local speech engine found (install espeak-ng or spd-say).', 4500);
                  }
                } catch (e) { flash(String(e)); }
              })))
        : null),
    group('Dictation',
      row('Agent key', 'Hold: speak while holding the shortcut, release to send. Toggle: press once to start, again to stop.',
        seg([['hold', 'Hold'], ['toggle', 'Toggle']], S.summon_mode === 'toggle' ? 'toggle' : 'hold', (v) => change({ summon_mode: v }))),
      row('Dictation key', 'Hold: talk while you hold the key. Toggle: press once to start, again to stop.',
        seg([['hold', 'Hold'], ['toggle', 'Toggle']], S.dictate_mode === 'toggle' ? 'toggle' : 'hold', (v) => change({ dictate_mode: v }))),
      row('Clean up speech', 'Removes filler words like “um” and “you know”, and fixes punctuation.', toggle(S.smart_clean, (v) => change({ smart_clean: v }))),
      row('Lower other sound while talking', 'Turns music and videos down while Brain listens.', toggle(S.duck, (v) => change({ duck: v }))),
      row('Sounds', 'Short tones when listening starts, stops and a reply arrives.', toggle(S.sounds, (v) => change({ sounds: v })))),
  ];
}

let memTimer = 0;
let skillsTimer = 0;
let instTimer = 0;
async function reloadMemoryFiles() {
  [memoryText, skillsText, diaryText, instructionsText] = await Promise.all([
    invoke<string>('get_memory').catch(() => memoryText),
    invoke<string>('get_skills').catch(() => skillsText),
    invoke<string>('get_dream_diary').catch(() => diaryText),
    invoke<string>('get_instructions').catch(() => instructionsText),
  ]);
  memoryLoaded = true;
}

function memoryPage() {
  const d = status.dream;
  const threshold = Math.max(2, S.dream_every || 5);
  const dreamStatus = d.running
    ? 'Dreaming now — consolidating recent conversations and habits in read-only mode…'
    : d.total_dreams > 0
      ? `Last improved ${ago(d.last_dream_ts)} · ${d.total_dreams} ${d.total_dreams === 1 ? 'cycle' : 'cycles'} · ${d.turns_since_dream}/${threshold} turns to next dream.${d.last_summary ? ` ${d.last_summary}` : ''}`
      : `${d.turns_since_dream}/${threshold} turns until first automatic dream. Runs silently in read-only mode while idle.`;

  const dreamBtn = btn(d.running ? 'Dreaming…' : 'Dream now', async () => {
    try {
      await invoke<boolean>('run_dream');
      status.dream = { ...status.dream, running: true };
      render();
      flash('Dreaming — learning from recent habits…', 3000);
    } catch (e) {
      flash(String(e), 4500);
    }
  }, { kind: 'primary' });
  if (d.running) dreamBtn.disabled = true;

  const revertBtn = d.can_revert && !d.running
    ? btn('Revert last', async () => {
        try {
          status.dream = await invoke<DreamState>('revert_dream');
          await reloadMemoryFiles();
          render();
          flash('Restored memory and playbooks from before last dream', 3000);
        } catch (e) {
          flash(String(e), 4000);
        }
      })
    : null;

  const skillsArea = h('textarea', {
    class: 'editor',
    rows: 6,
    placeholder: '## Release checks\n- Trigger: preparing a release\n- Steps: run tests, clippy, and build before tagging',
    spellcheck: 'false',
    oninput: (e: Event) => {
      skillsText = (e.target as HTMLTextAreaElement).value;
      skillsDirty = true;
      clearTimeout(skillsTimer);
      skillsTimer = window.setTimeout(async () => {
        skillsDirty = false;
        await invoke('save_skills', { text: skillsText }).catch((err) => flash(String(err)));
        flash('Playbooks saved', 1500);
      }, 450);
    },
  });
  skillsArea.value = skillsText;

  const memArea = h('textarea', {
    class: 'editor',
    rows: 7,
    placeholder: '- Prefer concise replies\n- Default package manager is pnpm\n- Primary editor is Neovim',
    spellcheck: 'false',
    oninput: (e: Event) => {
      memoryText = (e.target as HTMLTextAreaElement).value;
      memDirty = true;
      clearTimeout(memTimer);
      memTimer = window.setTimeout(async () => {
        memDirty = false;
        await invoke('save_memory', { text: memoryText }).catch((err) => flash(String(err)));
        flash('Memory saved', 1500);
      }, 450);
    },
  });
  memArea.value = memoryText;

  const instArea = h('textarea', {
    class: 'editor',
    rows: 9,
    spellcheck: 'false',
    oninput: (e: Event) => {
      instructionsText = (e.target as HTMLTextAreaElement).value;
      instDirty = true;
      clearTimeout(instTimer);
      instTimer = window.setTimeout(async () => {
        instDirty = false;
        await invoke('save_instructions', { text: instructionsText }).catch((err) => flash(String(err)));
        flash('Instructions saved', 1500);
      }, 450);
    },
  });
  instArea.value = instructionsText;

  return [
    h('header', {}, h('h1', {}, 'Memory & Dream'), h('p', {}, 'Plain markdown files you own. Brain learns from your habits while idle and shares memory and playbooks with every agent CLI.')),
    group('Self-improvement (Dream)',
      row('Auto-improve from habits', 'While idle, Brain reviews recent turns and dictations in read-only mode to clean up memory and distill recurring workflows into playbooks.',
        toggle(S.auto_dream, (v) => change({ auto_dream: v }))),
      S.auto_dream
        ? row('Consolidate every', 'How many completed turns before Brain runs a background Dream pass (or after 12 hours).',
            seg([['3', '3 turns'], ['5', '5 turns'], ['10', '10 turns']], String(S.dream_every || 5), (v) => change({ dream_every: Number(v) })))
        : null,
      row('Dream consolidation', dreamStatus, h('div', { class: 'inline' }, revertBtn, dreamBtn)),
      diaryText.trim() ? h('div', { class: 'diary', html: md(diaryText) }) : null),
    group('Learned habits & playbooks (skills.md)',
      row('Reusable workflows', 'Distilled automatically by Dream from tasks that worked well, and injected into future runs. Edit or remove anything here.',
        btn('Open folder', () => invoke('open_path', { path: status.config }))),
      skillsArea),
    group('Persistent memory (memory.md)',
      row('What Brain remembers', 'Say “remember that…” anytime or let Dream extract durable preferences automatically.', null),
      memArea),
    group('Assistant instructions (instructions.md)',
      row('Custom behavior', 'Appended to the agent’s system prompt. Recoverable safety rules (Trash instead of permanent delete) always stay active.',
        btn('Reset to default', async () => {
          instructionsText = await invoke<string>('reset_instructions');
          render();
          flash('Restored default instructions', 2000);
        })),
      instArea),
  ];
}

function shortcutsPage() {
  const other = status.platform === 'linux' && !status.hyprland;
  const cmdRow = (keys: string, desc: string) =>
    h('div', { class: 'row' }, h('div', { class: 'rl' }, h('div', { class: 'rt' }, desc)), kbd(keys));
  return [
    h('header', {}, h('h1', {}, 'Shortcuts'), h('p', {}, 'Click a shortcut, then press the new keys. Esc keeps the old one.')),
    group('Global keys',
      row('Talk to your agent', S.summon_mode === 'toggle' ? 'Press once to start listening, again to send. Esc cancels.' : 'Hold to talk to your agent, release to send. Esc cancels.', keyRecorder(S.summon_key, (v) => change({ summon_key: v }))),
      row('Type with your voice', 'Dictates straight into the app you are using.', keyRecorder(S.dictate_key, (v) => change({ dictate_key: v }))),
      row('Paste last dictation', 'Pastes your most recent dictation again if the target field missed it.', keyRecorder(S.paste_last_key, (v) => change({ paste_last_key: v })))),
    status.hyprland ? h('p', { class: 'rd after' }, 'Brain adds these to Hyprland for you. No config editing needed.') : null,
    other ? h('div', { class: 'hint' }, h('div', { class: 'rd' }, 'If a shortcut does nothing, add it in your desktop’s keyboard settings with one of these commands:'), code('brain summon'), code('brain dictate'), code('brain paste-last')) : null,
    group('Voice & HUD commands',
      cmdRow('Enter', 'Send recording or typed prompt'),
      cmdRow('Esc', 'Cancel, silence speech, or dismiss card'),
      row('Voice phrases', 'Say “plan …”, “look at my screen”, “stay with me”, “background”, “stop”, “undo”, “fork and try …”, “remember …”, “dream”, “quiet”, or “use Claude …”.', null)),
  ];
}

function generalPage() {
  const updateDesc = checkingUpdate
    ? 'Checking GitHub Releases…'
    : updateInfo
      ? (updateInfo.available ? `Version ${updateInfo.latest} is available (you have ${updateInfo.current}).` : `You are up to date (v${updateInfo.current}).`)
      : `Installed version ${status.version}.`;
  const updateAction = updateInfo?.available
    ? btn(`Download v${updateInfo.latest}`, () => invoke('open_path', { path: updateInfo!.url }), { kind: 'primary' })
    : btn(checkingUpdate ? 'Checking…' : 'Check now', async () => {
        if (checkingUpdate) return;
        checkingUpdate = true;
        render();
        try {
          updateInfo = await invoke<UpdateInfo>('check_update');
        } catch (e) {
          flash(String(e), 5000);
        } finally {
          checkingUpdate = false;
          render();
        }
      });

  return [
    h('header', {}, h('h1', {}, 'General')),
    group('System',
      row('Launch at login', 'Start Brain quietly in the background when you sign in.', toggle(S.autostart, (v) => change({ autostart: v }))),
      row('Data folder', status.config, btn('Open', () => invoke('open_path', { path: status.config })))),
    group('About',
      row('Updates', updateDesc, updateAction),
      row('Brain', `Version ${status.version} · MIT License`, btn('GitHub', () => invoke('open_path', { path: REPO }))),
      row('Quit Brain', 'Stops Brain until you open it again.', h('button', { class: 'btn danger', onclick: () => invoke('quit') }, 'Quit'))),
  ];
}

async function go(p: Page) {
  page = p;
  if (p === 'memory' && !memoryLoaded) {
    await reloadMemoryFiles();
  }
  render();
  main.scrollTop = 0;
}

function render() {
  if (!S) return;
  nav.replaceChildren(
    h('div', { class: 'brand' }, h('span', { class: 'mark' }), 'Brain'),
    ...PAGES.map(([id, label]) => h('button', { class: id === page ? 'on' : '', onclick: () => go(id) }, label)),
  );
  const scroll = main.scrollTop;
  const build = { start: startPage, agent: agentPage, voice: voicePage, memory: memoryPage, shortcuts: shortcutsPage, general: generalPage }[page];
  main.replaceChildren(...build().filter((n): n is HTMLElement => !!n));
  main.scrollTop = scroll;
  note.textContent = toast;
}

listen<Settings>('settings', ({ payload }) => { S = payload; });
listen<DreamState>('dream', async ({ payload }) => {
  const wasRunning = status.dream.running;
  status.dream = payload;
  if (wasRunning && !payload.running) {
    await reloadMemoryFiles();
    if (payload.last_summary) flash(`Dreamed: ${payload.last_summary}`, 4000);
  }
  if (page === 'memory') render();
});
window.addEventListener('focus', async () => {
  if (document.querySelector('.key.rec')) return;
  status = await invoke<Status>('status');
  if (page === 'memory' && !memDirty && !skillsDirty && !instDirty) {
    await reloadMemoryFiles();
  }
  render();
});

(async () => {
  [S, status] = await Promise.all([invoke<Settings>('get_settings'), invoke<Status>('status')]);
  render();
})();
