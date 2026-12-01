import { h } from './ui';
import factoryLogo from './assets/factory.png';
import claudeLogo from './assets/claude.svg';
import codexLogo from './assets/codex.svg';
import antigravityLogo from './assets/antigravity.svg';

export type Engine = 'droid' | 'claude' | 'codex' | 'antigravity';
export interface Settings {
  engine: Engine;
  models: Record<string, string>;
  efforts: Record<string, string>;
  autonomy: string;
  voice: string;
  smart_clean: boolean;
  duck: boolean;
  sounds: boolean;
  speak_replies: boolean;
  follow_up: boolean;
  share_context: boolean;
  auto_dream: boolean;
  dream_every: number;
  tts_voice: string;
  summon_key: string;
  summon_mode: string;
  dictate_key: string;
  paste_last_key: string;
  dictate_mode: string;
  default_cwd: string;
  autostart: boolean;
}
export interface DreamState {
  last_dream_ts: number;
  turns_since_dream: number;
  total_dreams: number;
  last_summary: string;
  running: boolean;
  can_revert: boolean;
}
export interface Status {
  engines: Record<string, boolean>;
  voices: Record<string, boolean>;
  stt: string;
  tts: string | null;
  helpers: Record<string, boolean>;
  memory_count: number;
  skills_count: number;
  has_custom_instructions: boolean;
  dream: DreamState;
  platform: string;
  hyprland: boolean;
  config: string;
  version: string;
}
export interface Turn {
  prompt: string;
  reply: string;
  steps: string[];
  ts: number;
  duration_ms: number;
  ok: boolean;
  engine: string;
}
export interface Dictation {
  text: string;
  ts: number;
}

export const NAMES: Record<Engine, string> = { droid: 'Factory', claude: 'Claude Code', codex: 'Codex', antigravity: 'Gemini' };
export const ORDER: Engine[] = ['droid', 'claude', 'codex', 'antigravity'];
const LOGOS: Record<Engine, string> = { droid: factoryLogo, claude: claudeLogo, codex: codexLogo, antigravity: antigravityLogo };
export const logo = (e: Engine, size = 14) =>
  h('img', { class: 'logo', src: LOGOS[e] ?? LOGOS.droid, width: size, height: size, alt: NAMES[e] ?? e, title: NAMES[e] ?? e, draggable: 'false' });
export interface ModelOption {
  id: string;
  label: string;
  supports_reasoning?: boolean;
  efforts?: string[];
  default_effort?: string;
  is_default?: boolean;
  custom?: boolean;
  deprecated?: boolean;
}
// Fallback per-engine picks used when live CLI discovery is unavailable.
export const MODELS: Record<Engine, [string, string][]> = {
  droid: [
    ['', 'Default (Opus 5.5)'], ['auto', 'Auto Model'], ['claude-opus-5-5', 'Opus 5.5'], ['claude-fable-5.1', 'Fable 5.1'],
    ['claude-sonnet-5', 'Sonnet 5'], ['claude-haiku-4-5-20251001', 'Haiku 4.5'], ['gpt-6-astra', 'GPT-6 Astra'],
    ['gpt-6.1-sol', 'GPT-6.1 Sol'], ['gpt-5.3-codex', 'GPT-5.3-Codex'], ['gemini-3.8-flash', 'Gemini 3.8 Flash'], ['kimi-k3', 'Kimi K3'],
  ],
  claude: [['', 'Default'], ['haiku', 'Haiku 5.5'], ['sonnet', 'Sonnet 5'], ['opus', 'Opus 5.5'], ['fable', 'Fable 5.1']],
  codex: [['', 'Default'], ['gpt-5.3-codex', 'GPT-5.3 Codex'], ['gpt-5.3-codex-fast', 'GPT-5.3 Codex Fast']],
  antigravity: [
    ['', 'Default'], ['gemini-4-hydrogen-medium', 'Gemini 4 Hydrogen (Medium)'], ['gemini-4-hydrogen-high', 'Gemini 4 Hydrogen (High)'],
    ['gemini-3.8-flash-medium', 'Gemini 3.8 Flash (Medium)'], ['gemini-3.8-flash-high', 'Gemini 3.8 Flash (High)'], ['claude-sonnet-4-6', 'Claude Sonnet 4.6'],
  ],
};
// Reasoning effort options valid for each CLI. Default means the tool picks.
export const EFFORTS: Record<Engine, [string, string][]> = {
  droid: [['', 'Default'], ['off', 'Off'], ['low', 'Low'], ['medium', 'Medium'], ['high', 'High'], ['xhigh', 'XHigh'], ['max', 'Max']],
  claude: [['', 'Default'], ['low', 'Low'], ['medium', 'Medium'], ['high', 'High'], ['xhigh', 'XHigh'], ['max', 'Max']],
  codex: [['', 'Default'], ['low', 'Low'], ['medium', 'Medium'], ['high', 'High'], ['xhigh', 'XHigh']],
  antigravity: [['', 'Default'], ['low', 'Low'], ['medium', 'Medium'], ['high', 'High'], ['xhigh', 'XHigh'], ['max', 'Max']],
};
export type Voice = 'droid' | 'claude' | 'codex';
export const VOICES: Voice[] = ['droid', 'claude', 'codex'];
export const VOICE_NAMES: Record<Voice, string> = { droid: 'Factory', claude: 'Claude', codex: 'ChatGPT' };
export const voiceReady = (s: Status) => !!s.voices[s.stt];
export const emptyDream = (): DreamState => ({
  last_dream_ts: 0, turns_since_dream: 0, total_dreams: 0, last_summary: '', running: false, can_revert: false,
});
export const emptyStatus = (): Status => ({
  engines: {}, voices: {}, stt: 'none', tts: null, helpers: {}, memory_count: 0, skills_count: 0,
  has_custom_instructions: false, dream: emptyDream(), platform: '', hyprland: false, config: '', version: '',
});
