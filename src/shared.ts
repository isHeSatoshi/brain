import { h } from './ui';
import factoryLogo from './assets/factory.png';
import claudeLogo from './assets/claude.svg';
import codexLogo from './assets/codex.svg';
import antigravityLogo from './assets/antigravity.svg';

export type Engine = 'droid' | 'claude' | 'codex' | 'antigravity';
export interface Settings {
  engine: Engine; models: Record<string, string>; efforts: Record<string, string>; autonomy: string; voice: string;
  smart_clean: boolean; duck: boolean; sounds: boolean; summon_key: string; dictate_key: string; dictate_mode: string;
  default_cwd: string; autostart: boolean;
}
export interface Status { engines: Record<string, boolean>; voices: Record<string, boolean>; stt: string; platform: string; hyprland: boolean; config: string; version: string }

export const NAMES: Record<Engine, string> = { droid: 'Factory', claude: 'Claude Code', codex: 'Codex', antigravity: 'Gemini' };
export const ORDER: Engine[] = ['droid', 'claude', 'codex', 'antigravity'];
const LOGOS: Record<Engine, string> = { droid: factoryLogo, claude: claudeLogo, codex: codexLogo, antigravity: antigravityLogo };
export const logo = (e: Engine, size = 14) =>
  h('img', { class: 'logo', src: LOGOS[e] ?? LOGOS.droid, width: size, height: size, alt: NAMES[e] ?? e, title: NAMES[e] ?? e, draggable: 'false' });
// Curated per-engine picks. A saved value that is not listed is shown as-is, so newer models still work.
export const MODELS: Record<Engine, [string, string][]> = {
  droid: [
    ['', 'Default (Opus 5.5)'], ['auto', 'Auto'], ['claude-haiku-5-5', 'Haiku 5.5'], ['claude-haiku-4-5-20251001', 'Haiku 4.5'],
    ['claude-sonnet-5', 'Sonnet 5'], ['claude-opus-5-5', 'Opus 5.5'], ['claude-fable-5.1', 'Fable 5.1'],
    ['gpt-6.1-sol', 'GPT-6.1 Sol'], ['gpt-5.3-codex', 'GPT-5.3 Codex'], ['gemini-3.8-flash', 'Gemini 3.8 Flash'], ['kimi-k3', 'Kimi K3'],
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
export const emptyStatus = (): Status => ({ engines: {}, voices: {}, stt: 'none', platform: '', hyprland: false, config: '', version: '' });
