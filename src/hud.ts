import { invoke } from '@tauri-apps/api/core';
import { listen } from '@tauri-apps/api/event';
import { getCurrentWebview } from '@tauri-apps/api/webview';
import { cue, setSounds } from './sound';
import { ago, btn, clock, h, icon, md } from './ui';
import { emptyStatus, logo, NAMES, ORDER, voiceReady as ready, type Engine, type Settings, type Status } from './shared';

interface Ctx { app_name: string; window_title: string; cwd?: string | null; git_repo?: string | null; git_branch?: string | null; code: boolean }
interface AgentEvent { run: number; kind: string; session?: string; text?: string; needs_approval?: boolean }
interface Thread { session: string; engine: Engine; title: string; cwd?: string | null; last: string; ts: number; ok: boolean }
interface Run {
  id: number; engine: Engine; prompt: string; session?: string; cwd?: string; spec: boolean; autonomy: string;
  status: 'running' | 'done' | 'error'; text: string; step: string;
  approval: boolean; started: number; fg: boolean; undo: boolean; hidden: boolean;
}
interface RunReq { prompt: string; spec?: boolean; fork?: boolean; files?: string[]; fg?: boolean; session?: string; engine?: Engine; autonomy?: string; cwd?: string }
type Mode = 'idle' | 'listening' | 'transcribing' | 'dictating' | 'typing';

const NEXT_LEVEL: Record<string, string> = { read: 'low', low: 'medium', medium: 'high' };
const NEXT_LABEL: Record<string, string> = { low: 'Allow edits', medium: 'Allow build & run', high: 'Allow full access' };
let S: Settings;
let status: Status = emptyStatus();
let ctx: Ctx | null = null;
const runs = new Map<number, Run>();
let mode: Mode = 'idle';
let panel: 'none' | 'threads' = 'none';
let attachments: string[] = [];
let focus: { engine: Engine; session: string; title: string; cwd?: string } | null = null;
let nextSpec = false;
let recStart = 0;
let confirmUndo: { run: number; changed: string[]; created: string[] } | null = null;
let threads: Thread[] = [];
let showRunning = false;
const voiceReady = () => ready(status);

// ---------- skeleton ----------
const app = document.getElementById('app')!;
const stack = h('div', { class: 'stack' });
const note = h('div', { class: 'note' });
const files = h('div', { class: 'files' });
const input = h('input', { class: 'input', spellcheck: 'false', autocomplete: 'off' });
const wave = h('canvas', { class: 'wave', width: 240, height: 56 });
const timer = h('span', { class: 'timer' });
const chip = h('button', { class: 'chip', onclick: () => cycleEngine() });
const busy = h('button', { class: 'busy', title: 'Running', onclick: () => { showRunning = !showRunning; renderStack(); } }, h('span', { class: 'ring' }));
const tool = (name: string, title: string, fn: () => void) => h('button', { class: 'ib', title, onclick: (e: Event) => { e.stopPropagation(); fn(); } }, icon(name));
const pill = h('div', { class: 'pill' },
  h('div', { class: 'tools' },
    tool('mic', 'Talk', () => startListening()),
    tool('type', 'Type', () => openTyping()),
    tool('threads', 'Threads', () => togglePanel('threads')),
    tool('gear', 'Settings', () => invoke('open_settings'))),
  busy,
  h('button', { class: 'ib cancel', title: 'Cancel (Esc)', onclick: () => (mode === 'typing' ? collapse() : cancelListening()) }, icon('x')),
  wave, timer,
  h('div', { class: 'dots' }, h('i'), h('i'), h('i')),
  chip, input,
  h('button', { class: 'ib send', title: 'Send (Enter)', onclick: () => (mode === 'typing' ? sendTyped() : finishListening(true)) }, icon('up')),
);
app.append(stack, note, files, pill);

// ---------- layout: only the visible content takes input ----------
let lastSize = '';
let fitQueued = false;
function fit() {
  if (fitQueued) return;
  fitQueued = true;
  requestAnimationFrame(() => {
    fitQueued = false;
    const r = app.getBoundingClientRect();
    const width = Math.ceil(r.width);
    const height = Math.ceil(r.height);
    const rects = [pill, note, ...files.children, ...stack.children]
      .map((el) => el.getBoundingClientRect())
      .filter((b) => b.width > 0 && b.height > 0)
      .map((b) => [b.x, b.y, b.width, b.height].map(Math.round));
    const key = JSON.stringify([width, height, rects]);
    if (key !== lastSize) {
      lastSize = key;
      invoke('resize_hud', { width, height, rects }).catch(() => {});
    }
  });
}
const sizes = new ResizeObserver(fit);
[app, pill, stack, note, files].forEach((el) => sizes.observe(el));
new MutationObserver(() => { [...stack.children].forEach((el) => sizes.observe(el)); fit(); }).observe(stack, { childList: true });
app.addEventListener('transitionend', fit);

let noteTimer = 0;
function flash(msg: string, ms = 3200) {
  note.textContent = msg;
  clearTimeout(noteTimer);
  if (msg) noteTimer = window.setTimeout(() => flash(''), ms);
  fit();
}

function renderPill() {
  pill.dataset.mode = mode;
  const running = [...runs.values()].filter((r) => r.status === 'running');
  pill.classList.toggle('is-busy', running.length > 0);
  const last = running[running.length - 1];
  busy.replaceChildren(h('span', { class: 'ring' }), last ? logo(last.engine, 12) : '');
  busy.title = running.length ? `${running.length} running · click to view` : '';
  if (S) {
    const model = S.models?.[focus?.engine ?? S.engine];
    chip.replaceChildren(logo(focus?.engine ?? S.engine, 15));
    chip.title = `${NAMES[focus?.engine ?? S.engine]}${model ? ` · ${model}` : ''} · click to switch`;
  }
  input.placeholder = focus ? `Reply to “${focus.title.slice(0, 40)}”` : nextSpec ? 'What should I plan?' : `Ask ${NAMES[S?.engine ?? 'droid']}…`;
  fit();
}

function renderFiles() {
  files.replaceChildren(
    ...attachments.map((f, i) =>
      h('span', { class: 'file', title: f }, icon('file'), f.split(/[\\/]/).pop() ?? f,
        h('button', { class: 'x', onclick: () => { attachments.splice(i, 1); renderFiles(); } }, icon('x')))),
  );
  fit();
}

// ---------- waveform ----------
const levels = new Array(28).fill(0);
let waveTimer = 0;
function loopWave() {
  clearInterval(waveTimer);
  levels.fill(0);
  waveTimer = window.setInterval(async () => {
    if (mode !== 'listening' && mode !== 'dictating') return clearInterval(waveTimer);
    const l = await invoke<number>('level').catch(() => 0);
    levels.push(l);
    levels.shift();
    timer.textContent = clock(Date.now() - recStart);
    drawWave();
  }, 45);
}
function drawWave() {
  const g = wave.getContext('2d')!;
  const { width: w, height: ht } = wave;
  g.clearRect(0, 0, w, ht);
  const bw = w / levels.length;
  g.fillStyle = '#fff';
  levels.forEach((l, i) => {
    const bh = Math.max(5, Math.min(1, l * 1.7) * (ht - 6));
    g.beginPath();
    g.roundRect(i * bw + bw * 0.3, (ht - bh) / 2, bw * 0.4, bh, bw * 0.2);
    g.fill();
  });
}

// ---------- modes ----------
function collapse(giveBackFocus = true) {
  if (mode === 'listening' || mode === 'dictating') invoke('cancel_recording').catch(() => {});
  mode = 'idle';
  input.blur();
  renderPill();
  if (giveBackFocus) invoke('refocus').catch(() => {});
}

function openTyping() {
  if (mode === 'listening') return;
  mode = 'typing';
  renderPill();
  invoke('focus_hud').catch(() => {});
  requestAnimationFrame(() => input.focus());
}

async function startListening() {
  if (mode !== 'idle' && mode !== 'typing') return;
  if (!voiceReady()) {
    openTyping();
    flash('Sign in to a voice service first. Opening settings…', 4500);
    invoke('open_settings');
    return;
  }
  try {
    await invoke('start_recording');
  } catch (e) {
    flash(String(e), 5000);
    return openTyping();
  }
  mode = 'listening';
  recStart = Date.now();
  cue.start();
  loopWave();
  renderPill();
}

async function finishListening(send: boolean) {
  if (mode !== 'listening') return;
  mode = 'transcribing';
  cue.stop();
  renderPill();
  try {
    const t = await invoke<string>('stop_recording', { clean: true });
    if (!t.trim()) { flash("Didn't catch that"); collapse(); }
    else if (send) await submit(t);
    else { mode = 'typing'; input.value = t; renderPill(); input.focus(); }
  } catch (e) {
    flash(String(e), 6000);
    cue.error();
    openTyping();
  }
}

async function cancelListening() {
  await invoke('cancel_recording').catch(() => {});
  collapse();
}

async function onDictate(pressed: boolean, forceToggle: boolean) {
  const hold = !forceToggle && S.dictate_mode === 'hold';
  if (mode === 'dictating') {
    if (hold ? !pressed : pressed) await finishDictation();
    return;
  }
  if (!pressed || mode !== 'idle') return;
  status = await invoke<Status>('status').catch(() => status);
  if (!voiceReady()) { flash('Sign in to a voice service first. Opening settings…', 4500); invoke('open_settings'); return; }
  try {
    await invoke('start_recording');
    mode = 'dictating';
    recStart = Date.now();
    cue.start();
    loopWave();
    renderPill();
  } catch (e) {
    flash(String(e));
  }
}

async function finishDictation() {
  mode = 'transcribing';
  cue.stop();
  renderPill();
  try {
    const t = await invoke<string>('stop_recording', { clean: true });
    mode = 'idle';
    renderPill();
    if (t) await invoke('paste_text', { text: t });
    else flash("Didn't catch that");
  } catch (e) {
    mode = 'idle';
    renderPill();
    flash(String(e), 6000);
  }
}

function sendTyped() {
  const v = input.value.trim();
  if (!v) return;
  input.value = '';
  submit(v);
}

// ---------- intents & runs ----------
const ALIASES: Record<string, Engine> = { factory: 'droid', droid: 'droid', claude: 'claude', codex: 'codex', openai: 'codex', chatgpt: 'codex', gemini: 'antigravity', antigravity: 'antigravity' };
const latest = (pred: (r: Run) => boolean) => [...runs.values()].reverse().find(pred);

async function submit(raw: string) {
  let text = raw.trim();
  if (!text) return;
  const low = text.toLowerCase().replace(/[.!?]+$/, '').trim();
  const running = latest((r) => r.status === 'running');
  const done = (msg?: string) => { if (msg) flash(msg); collapse(); };

  if (/^(stop|cancel|abort|kill)( it| that| this| the task| everything)?$/.test(low)) {
    if (running) await invoke('stop_run', { run: running.id });
    return done(running ? 'Stopping…' : 'Nothing is running');
  }
  if (/^(undo|rewind|revert)( that| it| this| the last( change| run)?)?$/.test(low)) {
    const r = latest((r) => r.undo && r.status !== 'running');
    mode = 'idle';
    renderPill();
    return r ? askUndo(r.id) : done('Nothing to undo');
  }
  if (/^(send (it |this )?to (the )?background|background( it)?|go to background)$/.test(low)) {
    if (running) running.fg = false;
    showRunning = false;
    renderStack();
    return done('Running in background');
  }
  if (/^(stay with me|foreground|bring (it )?to (the )?front|show me)$/.test(low)) {
    if (running) { running.fg = true; running.hidden = false; }
    renderStack();
    return done();
  }
  if (/^(open|show|continue)( it| this| that)? in (the )?terminal$/.test(low)) {
    const r = latest((r) => !!r.session);
    if (r?.session) await openTerminal(r.engine, r.session, r.cwd);
    return done(r?.session ? '' : 'No session to open yet');
  }
  let m = low.match(/^(?:use|switch to)\s+(factory|droid|claude|codex|openai|chatgpt|gemini|antigravity)\b/);
  if (m) {
    S.engine = ALIASES[m[1]];
    focus = null;
    await saveSettings();
    text = text.slice(m[0].length).replace(/^[\s,.:;-]+/, '');
    if (!text) return done(`Using ${NAMES[S.engine]}`);
  }
  let spec = nextSpec;
  nextSpec = false;
  m = text.match(/^(?:plan|spec)(?:\s+(?:out|mode|this|it))?[\s,:;-]+/i);
  if (m) { spec = true; text = text.slice(m[0].length); }
  let fork = false;
  m = text.match(/^fork(?:\s+(?:it|this))?(?:\s+and)?\s+(?:try|attempt)\b[\s,:]*/i);
  if (m) { fork = true; text = text.slice(m[0].length) || 'Try a different approach.'; }
  m = text.match(/^new (?:thread|chat|task|session)\b[\s,:;-]*/i);
  if (m) { focus = null; text = text.slice(m[0].length); }
  let fg = false;
  const stay = /[,\s]*(?:and\s+)?stay with me[.!]?/i;
  if (stay.test(text)) { fg = true; text = text.replace(stay, ' ').trim(); }

  const shots = [...attachments];
  if (/\b(look at|see|check|read|what'?s on|what is on|on) (my |the |this )?screen\b/i.test(text)) {
    try { shots.push(await invoke<string>('screenshot')); } catch (e) { flash(String(e)); }
  }
  const session = fork ? focus?.session ?? latest((r) => !!r.session)?.session : undefined;
  attachments = [];
  renderFiles();
  await startRun({ prompt: text || 'Continue.', spec, fork: fork && !!session, files: shots, fg, session });
}

async function startRun(o: RunReq) {
  const engine = o.engine ?? focus?.engine ?? S.engine;
  const session = o.session ?? focus?.session;
  const cwd = o.cwd ?? focus?.cwd ?? (ctx?.code ? ctx.git_repo || ctx.cwd || undefined : undefined) ?? (S.default_cwd || undefined);
  const autonomy = o.autonomy ?? S.autonomy;
  try {
    const id = await invoke<number>('run_agent', {
      opts: { engine, prompt: o.prompt, model: '', autonomy, spec: !!o.spec, session: session ?? null, fork: !!o.fork, cwd: cwd ?? null, files: o.files ?? [] },
    });
    for (const r of runs.values()) if (r.status !== 'running') r.hidden = true;
    runs.set(id, {
      id, engine, prompt: o.prompt, session, cwd, spec: !!o.spec, autonomy, status: 'running', text: '', step: '',
      approval: false, started: Date.now(), fg: !!o.fg, undo: false, hidden: false,
    });
    focus = null;
    cue.sent();
    renderStack();
    collapse();
  } catch (e) {
    flash(String(e), 6000);
    cue.error();
  }
}

async function arrive(r: Run) {
  r.hidden = false;
  if (r.status === 'done' && !r.approval) cue.done(); else cue.error();
  r.undo = await invoke<{ changed: string[]; created: string[] }>('rewind_preview', { run: r.id })
    .then((p) => p.changed.length + p.created.length > 0)
    .catch(() => false);
  renderPill();
  renderStack();
}

async function openTerminal(engine: Engine, session: string, cwd?: string | null) {
  try { await invoke('open_terminal', { engine, session, cwd: cwd ?? null }); } catch (e) { flash(String(e)); }
}

async function askUndo(run: number) {
  try {
    const p = await invoke<{ changed: string[]; created: string[] }>('rewind_preview', { run });
    confirmUndo = { run, ...p };
    renderStack();
  } catch (e) {
    flash(String(e));
  }
}

function reply(r: Run, spec = false) {
  if (!r.session) return flash('This run has no session to continue');
  focus = { engine: r.engine, session: r.session, title: r.prompt, cwd: r.cwd };
  nextSpec = spec;
  r.hidden = true;
  renderStack();
  voiceReady() ? startListening() : openTyping();
}

// ---------- cards ----------
function runCard(r: Run): HTMLElement {
  const head = h('div', { class: 'head' },
    logo(r.engine),
    h('span', { class: 'title', title: r.prompt }, r.prompt),
    r.spec ? h('span', { class: 'tag' }, 'spec') : null,
    r.status === 'running' ? h('span', { class: 'elapsed', 'data-start': r.started }, clock(Date.now() - r.started)) : null,
    h('button', { class: 'ib sm', title: 'Dismiss', onclick: () => { r.hidden = true; if (r.status === 'running') r.fg = false; renderStack(); } }, icon('x')));
  const card = h('div', { class: `card ${r.status}${r.approval ? ' approval' : ''}` }, head);
  const body = (t: string) => h('div', { class: 'body', html: md(t) });
  const term = r.session ? btn('', () => openTerminal(r.engine, r.session!, r.cwd), { icon: 'term', title: 'Open in terminal' }) : null;
  const actions = h('div', { class: 'actions' });

  if (r.status === 'running') {
    card.append(h('div', { class: 'step' }, h('span', { class: 'spin' }), r.step || (r.spec ? 'Drafting a plan…' : 'Working…')));
    if (r.fg && r.text) card.append(body(r.text));
    actions.append(btn('Stop', () => invoke('stop_run', { run: r.id }), { icon: 'stop' }));
    if (term) actions.append(term);
  } else if (r.approval) {
    const next = NEXT_LEVEL[r.autonomy];
    card.append(h('div', { class: 'why' }, 'Needs your OK'), body(r.text || 'This step needs more permission.'));
    if (next && r.session) {
      actions.append(btn(NEXT_LABEL[next], () => { r.hidden = true; startRun({ prompt: 'Permission granted. Continue the task.', engine: r.engine, session: r.session, autonomy: next, cwd: r.cwd }); }, { kind: 'primary' }));
    }
    if (term) actions.append(term);
  } else if (r.status === 'error') {
    card.append(body(r.text || 'Something went wrong.'));
    actions.append(btn('Retry', () => { r.hidden = true; startRun({ prompt: r.prompt, engine: r.engine, cwd: r.cwd, spec: r.spec }); }));
    if (term) actions.append(term);
  } else if (r.spec) {
    card.append(body(r.text));
    actions.append(
      btn('Build it', () => { r.hidden = true; startRun({ prompt: 'Approved. Implement the spec now.', engine: r.engine, session: r.session, cwd: r.cwd, autonomy: S.autonomy === 'read' ? 'low' : S.autonomy }); }, { kind: 'primary' }),
      btn('Refine', () => reply(r, true)),
    );
  } else {
    card.append(body(r.text || 'Done.'));
    actions.append(
      btn('Reply', () => reply(r), { kind: 'primary' }),
      btn('', () => invoke('copy_text', { text: r.text }).then(() => flash('Copied')), { icon: 'copy', title: 'Copy' }),
      btn('', () => invoke('paste_text', { text: r.text }), { icon: 'paste', title: 'Paste into your app' }),
    );
    if (term) actions.append(term);
    if (r.undo) actions.append(btn('', () => askUndo(r.id), { icon: 'undo', title: 'Undo changes' }));
  }
  card.append(h('div', { class: 'foot' }, actions));
  return card;
}

function undoCard(c: { run: number; changed: string[]; created: string[] }): HTMLElement {
  const list = [...c.changed.map((f) => `restore ${f}`), ...c.created.map((f) => `remove ${f}`)];
  return h('div', { class: 'card approval' },
    h('div', { class: 'head' }, h('span', { class: 'title' }, 'Undo these changes?'), h('button', { class: 'ib sm', onclick: () => { confirmUndo = null; renderStack(); } }, icon('x'))),
    h('div', { class: 'body' }, h('ul', {}, ...list.slice(0, 10).map((l) => h('li', {}, h('code', {}, l)))), list.length > 10 ? `and ${list.length - 10} more` : ''),
    h('div', { class: 'foot' }, h('div', { class: 'actions' },
      btn('Undo', async () => {
        try {
          const p = await invoke<{ changed: string[]; created: string[] }>('rewind', { run: c.run });
          const r = runs.get(c.run);
          if (r) r.undo = false;
          flash(`Restored ${p.changed.length} · removed ${p.created.length}`);
        } catch (e) { flash(String(e)); }
        confirmUndo = null;
        renderStack();
      }, { kind: 'primary' }),
      btn('Keep', () => { confirmUndo = null; renderStack(); }))));
}

function threadsPanel(): HTMLElement {
  const items = threads.length
    ? threads.map((t) => h('div', { class: 'thread', onclick: () => { focus = { engine: t.engine, session: t.session, title: t.title, cwd: t.cwd ?? undefined }; panel = 'none'; renderStack(); openTyping(); } },
        logo(t.engine),
        h('div', { class: 'tmain' }, h('div', { class: 'ttitle' }, t.title || 'Untitled'), h('div', { class: 'tlast' }, t.last)),
        h('span', { class: 'ago' }, ago(t.ts)),
        h('button', { class: 'ib sm', title: 'Open in terminal', onclick: (e: Event) => { e.stopPropagation(); openTerminal(t.engine, t.session, t.cwd); } }, icon('term'))))
    : [h('div', { class: 'empty' }, 'Nothing yet')];
  return h('div', { class: 'card panel' },
    h('div', { class: 'head' }, h('span', { class: 'title' }, 'Threads'), h('button', { class: 'ib sm', onclick: () => togglePanel('threads') }, icon('x'))),
    h('div', { class: 'list' }, ...items));
}

let renderQueued = false;
function renderStack() {
  if (renderQueued) return;
  renderQueued = true;
  requestAnimationFrame(() => {
    renderQueued = false;
    const kids: HTMLElement[] = [];
    if (panel === 'threads') kids.push(threadsPanel());
    else {
      if (confirmUndo) kids.push(undoCard(confirmUndo));
      const visible = [...runs.values()].filter((r) => !r.hidden && (r.status !== 'running' || r.fg || showRunning)).slice(-3);
      kids.push(...visible.map(runCard));
    }
    const keepScroll = stack.querySelector('.scroll')?.scrollTop ?? 0;
    const bodies = [...stack.querySelectorAll('.body')].map((b) => b.scrollHeight - b.clientHeight - b.scrollTop < 8);
    stack.replaceChildren(...kids);
    const sc = stack.querySelector('.scroll');
    if (sc) sc.scrollTop = keepScroll;
    stack.querySelectorAll('.body').forEach((b, i) => { if (bodies[i] ?? true) b.scrollTop = b.scrollHeight; });
    fit();
  });
}

async function togglePanel(p: 'threads') {
  panel = panel === p ? 'none' : p;
  if (panel === 'threads') threads = await invoke<Thread[]>('list_threads');
  renderStack();
}

async function saveSettings() {
  try {
    const errs = await invoke<string[]>('save_settings', { settings: S });
    setSounds(S.sounds);
    if (errs.length) flash(errs.join(' · '), 7000);
  } catch (e) {
    flash(String(e));
  }
}

async function cycleEngine() {
  const installed = ORDER.filter((e) => status.engines[e]);
  const list = installed.length ? installed : ORDER;
  S.engine = list[(list.indexOf(S.engine) + 1) % list.length];
  focus = null;
  await saveSettings();
  renderPill();
  flash(NAMES[S.engine], 1200);
}

async function summon() {
  [ctx, status] = await Promise.all([invoke<Ctx>('context').catch(() => null), invoke<Status>('status').catch(() => status)]);
  if (mode === 'listening') return finishListening(true);
  if (mode === 'typing') return input.focus();
  voiceReady() ? startListening() : openTyping();
}

function onEscape() {
  if (mode === 'listening') return cancelListening();
  if (confirmUndo) { confirmUndo = null; return renderStack(); }
  if (panel !== 'none') { panel = 'none'; renderStack(); return collapse(); }
  if (mode === 'typing') { input.value = ''; focus = null; nextSpec = false; return collapse(); }
  const open = [...runs.values()].filter((r) => !r.hidden);
  if (open.length) { open.forEach((r) => { r.hidden = true; r.fg = false; }); showRunning = false; renderStack(); }
  collapse();
}

// ---------- wiring ----------
window.addEventListener('keydown', (e) => {
  if (e.key === 'Escape') { e.preventDefault(); onEscape(); }
  else if (e.key === 'Enter' && !e.shiftKey) {
    if (mode === 'listening') { e.preventDefault(); finishListening(true); }
    else if (document.activeElement === input) { e.preventDefault(); sendTyped(); }
  }
});

// Behave like a popover: clicking into another app folds Brain back to its small bar.
window.addEventListener('blur', () => {
  if (panel !== 'none') { panel = 'none'; renderStack(); }
  if (mode === 'typing') collapse(false);
});

stack.addEventListener('click', (e) => {
  const a = (e.target as HTMLElement).closest('a[data-href]');
  if (a) invoke('open_path', { path: a.getAttribute('data-href') });
});

window.setInterval(() => {
  stack.querySelectorAll<HTMLElement>('.elapsed').forEach((el) => (el.textContent = clock(Date.now() - Number(el.dataset.start))));
}, 1000);

listen<AgentEvent>('agent', ({ payload: e }) => {
  const r = runs.get(e.run);
  if (!r) return;
  if (e.session) r.session = e.session;
  switch (e.kind) {
    case 'text': r.text = r.text ? `${r.text}\n\n${e.text ?? ''}` : e.text ?? ''; break;
    case 'delta': r.text += e.text ?? ''; break;
    case 'tool': r.step = e.text ?? ''; break;
    case 'done':
    case 'error':
      r.status = e.kind;
      r.text = e.text || r.text;
      r.approval = !!e.needs_approval;
      arrive(r);
      return;
  }
  if (!r.hidden && (r.fg || showRunning)) renderStack();
});

listen<Settings>('settings', async ({ payload }) => {
  S = payload;
  setSounds(S.sounds);
  status = await invoke<Status>('status');
  renderPill();
});
listen('threads', async () => { if (panel === 'threads') { threads = await invoke<Thread[]>('list_threads'); renderStack(); } });
listen<{ name: string; pressed: boolean }>('trigger', ({ payload }) => {
  if (payload.name === 'summon') summon();
  else if (payload.name === 'dictate') onDictate(payload.pressed, false);
  else if (payload.name === 'dictate-toggle') onDictate(true, true);
});

getCurrentWebview().onDragDropEvent((ev) => {
  const p = ev.payload;
  if (p.type === 'enter' || p.type === 'over') pill.classList.add('drop');
  else {
    pill.classList.remove('drop');
    if (p.type === 'drop' && p.paths.length) { attachments.push(...p.paths); renderFiles(); openTyping(); }
  }
});

(async () => {
  [S, status] = await Promise.all([invoke<Settings>('get_settings'), invoke<Status>('status')]);
  setSounds(S.sounds);
  renderPill();
  renderStack();
  if (!status.engines[S.engine] && !ORDER.some((e) => status.engines[e])) flash('No agent CLI found: install droid, claude, codex or antigravity', 8000);
})();
