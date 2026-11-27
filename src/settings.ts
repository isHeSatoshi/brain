import { invoke } from '@tauri-apps/api/core';
import { listen } from '@tauri-apps/api/event';
import { btn, h, icon } from './ui';
import { emptyStatus, logo, NAMES, ORDER, voiceReady, type Engine, type Settings, type Status } from './shared';

type Page = 'start' | 'agent' | 'voice' | 'shortcuts' | 'general';
const PAGES: [Page, string][] = [['start', 'Get started'], ['agent', 'Agent'], ['voice', 'Voice'], ['shortcuts', 'Shortcuts'], ['general', 'General']];
const INSTALL: Record<Engine, string> = {
  droid: 'curl -fsSL https://app.factory.ai/cli | sh',
  claude: 'npm install -g @anthropic-ai/claude-code',
  codex: 'npm install -g @openai/codex',
  antigravity: 'Comes with the Antigravity app (antigravity.google)',
};
const REPO = 'https://github.com/isHeSatoshi/brain';

let S: Settings;
let status: Status = emptyStatus();
let page: Page = 'start';
let voiceMsg = '';
let voiceBusy = false;
let toast = '';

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
function change(patch: Partial<Settings>, rerender = true) {
  S = { ...S, ...patch };
  clearTimeout(saveTimer);
  saveTimer = window.setTimeout(async () => {
    try {
      const errs = await invoke<string[]>('save_settings', { settings: S });
      if (errs.length) flash(errs.join(' · '), 8000);
    } catch (e) {
      flash(String(e));
    }
  }, 250);
  if (rerender) render();
}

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

async function setupVoice() {
  voiceBusy = true;
  voiceMsg = 'Starting…';
  render();
  try {
    await invoke<string>('setup_voice');
    voiceMsg = '';
    status = await invoke<Status>('status');
    flash('Voice is ready');
  } catch (e) {
    voiceMsg = String(e);
  }
  voiceBusy = false;
  render();
}

function voiceCard() {
  const ok = voiceReady(status);
  return h('div', { class: `status ${ok ? 'ok' : ''}` },
    h('span', { class: 'dot' }),
    h('div', { class: 'rl' },
      h('div', { class: 'rt' }, ok ? 'Voice is ready' : 'Voice is not set up'),
      h('div', { class: 'rd' }, voiceMsg || (ok ? `Runs on this computer · ${status.stt}` : 'Downloads a 142 MB speech model. Nothing you say leaves this computer.'))),
    ok ? null : h('button', { class: 'btn primary', disabled: voiceBusy, onclick: setupVoice }, voiceBusy ? 'Setting up…' : 'Set up voice'));
}

// ---------- pages ----------
function startPage() {
  const installed = ORDER.filter((e) => status.engines[e]);
  const step = (n: number, done: boolean, title: string, desc: string | Node, action: Node | null) =>
    h('div', { class: `stp${done ? ' done' : ''}` }, h('span', { class: 'num' }, done ? icon('check') : String(n)),
      h('div', { class: 'rl' }, h('div', { class: 'rt' }, title), h('div', { class: 'rd' }, desc)), action);
  return [
    h('header', {}, h('h1', {}, 'Welcome to Brain'), h('p', {}, 'Talk to your coding agent from anywhere. It works in the background and shows the answer in a small card.')),
    h('div', { class: 'steps' },
      step(1, installed.length > 0, 'Pick an agent',
        installed.length ? `Using ${NAMES[S.engine]}. Found: ${installed.map((e) => NAMES[e]).join(', ')}.` : 'Install Factory, Claude Code, Codex or Gemini. Brain uses their command-line tools and your existing login.',
        btn(installed.length ? 'Change' : 'Show me', () => go('agent'))),
      step(2, voiceReady(status), 'Turn on voice', voiceReady(status) ? 'Speech-to-text runs on this computer.' : 'One click. Downloads a 142 MB model.',
        voiceReady(status) ? null : h('button', { class: 'btn primary', disabled: voiceBusy, onclick: setupVoice }, voiceBusy ? voiceMsg || 'Setting up…' : 'Set up voice')),
      step(3, true, 'Use your shortcuts', h('span', {}, kbd(S.summon_key), ' talk to your agent · ', kbd(S.dictate_key), S.dictate_mode === 'hold' ? ' hold to type with your voice' : ' type with your voice'),
        btn('Change', () => go('shortcuts')))),
    h('div', { class: 'try' }, h('button', { class: 'btn primary big', onclick: () => invoke('summon') }, 'Try it now'),
      h('span', { class: 'rd' }, 'Or hover the small bar at the bottom of your screen.')),
  ];
}

function agentPage() {
  const eng = S.engine;
  const cards = h('div', { class: 'engines' }, ...ORDER.map((e) =>
    h('button', { class: `eng${e === eng ? ' on' : ''}${status.engines[e] ? '' : ' off'}`, onclick: () => change({ engine: e }) },
      logo(e, 26), h('span', { class: 'en' }, NAMES[e]), h('span', { class: 'es' }, status.engines[e] ? 'Installed' : 'Not installed'))));
  return [
    h('header', {}, h('h1', {}, 'Agent'), h('p', {}, 'Brain runs the agent’s own command-line tool. No API keys needed.')),
    cards,
    status.engines[eng] ? null : h('div', { class: 'hint' }, h('div', { class: 'rd' }, `To install ${NAMES[eng]}, run this in a terminal, then sign in once:`), code(INSTALL[eng])),
    group('Behavior',
      row('Model', 'Leave empty to use the tool’s default model.', field(S.models[eng] ?? '', 'Default', (v) => change({ models: { ...S.models, [eng]: v } }, false))),
      row('Permissions', 'What the agent may do without asking. It asks before going further.',
        seg([['read', 'Read only'], ['low', 'Edit files'], ['medium', 'Build & run']], S.autonomy, (v) => change({ autonomy: v }))),
      row('Work folder', 'Empty: the project of the app you are in, otherwise your home folder.', field(S.default_cwd, 'Automatic', (v) => change({ default_cwd: v }, false)))),
  ];
}

function voicePage() {
  return [
    h('header', {}, h('h1', {}, 'Voice'), h('p', {}, 'Speech-to-text runs on this computer with Whisper.')),
    voiceCard(),
    group('Dictation',
      row('Dictation key', 'Hold: talk while you hold the key. Toggle: press once to start, again to stop.',
        seg([['hold', 'Hold'], ['toggle', 'Toggle']], S.dictate_mode, (v) => change({ dictate_mode: v }))),
      row('Clean up speech', 'Removes filler words like “um” and fixes punctuation.', toggle(S.smart_clean, (v) => change({ smart_clean: v }))),
      row('Lower other sound while talking', 'Turns music and videos down while Brain listens.', toggle(S.duck, (v) => change({ duck: v }))),
      row('Sounds', 'Short tones when listening starts, stops and a reply arrives.', toggle(S.sounds, (v) => change({ sounds: v })))),
    group('Advanced',
      row('Language', 'auto, or a language code like en, de, hi.', field(S.language, 'auto', (v) => change({ language: v || 'auto' }, false))),
      row('Speech command', 'Use your own speech-to-text. Brain passes {file} and reads the text it prints.', field(S.stt_cmd, 'Built-in', (v) => change({ stt_cmd: v }, false))),
      row('Voice model file', 'A Whisper ggml-*.bin file. Empty: the one Brain downloaded.', field(S.whisper_model, 'Automatic', (v) => change({ whisper_model: v }, false)))),
  ];
}

function shortcutsPage() {
  const other = status.platform === 'linux' && !status.hyprland;
  return [
    h('header', {}, h('h1', {}, 'Shortcuts'), h('p', {}, 'Click a shortcut, then press the new keys. Esc keeps the old one.')),
    group('Keys',
      row('Talk to your agent', 'Opens Brain and starts listening. Enter sends, Esc cancels.', keyRecorder(S.summon_key, (v) => change({ summon_key: v }))),
      row('Type with your voice', 'Types what you say into the app you are using.', keyRecorder(S.dictate_key, (v) => change({ dictate_key: v })))),
    status.hyprland ? h('p', { class: 'rd after' }, 'Brain adds these to Hyprland for you. No config editing needed.') : null,
    other ? h('div', { class: 'hint' }, h('div', { class: 'rd' }, 'If a shortcut does nothing, add it in your desktop’s keyboard settings with one of these commands:'), code('brain summon'), code('brain dictate')) : null,
  ];
}

function generalPage() {
  return [
    h('header', {}, h('h1', {}, 'General')),
    group('System',
      row('Launch at login', 'Start Brain when you sign in.', toggle(S.autostart, (v) => change({ autostart: v }))),
      row('Data folder', status.config, btn('Open', () => invoke('open_path', { path: status.config })))),
    group('About',
      row('Brain', `Version ${status.version}`, btn('GitHub', () => invoke('open_path', { path: REPO }))),
      row('Quit Brain', 'Stops Brain until you open it again.', h('button', { class: 'btn danger', onclick: () => invoke('quit') }, 'Quit'))),
  ];
}

function go(p: Page) {
  page = p;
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
  const build = { start: startPage, agent: agentPage, voice: voicePage, shortcuts: shortcutsPage, general: generalPage }[page];
  main.replaceChildren(...build().filter((n): n is HTMLElement => !!n));
  main.scrollTop = scroll;
  note.textContent = toast;
}

listen<string>('voice', ({ payload }) => { voiceMsg = payload; render(); });
listen<Settings>('settings', ({ payload }) => { S = payload; });
window.addEventListener('focus', async () => {
  if (voiceBusy || document.querySelector('.key.rec')) return;
  status = await invoke<Status>('status');
  render();
});

(async () => {
  [S, status] = await Promise.all([invoke<Settings>('get_settings'), invoke<Status>('status')]);
  render();
})();
